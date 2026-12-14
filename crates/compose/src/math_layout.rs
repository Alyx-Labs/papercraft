//! Mixed normal text + inline/display LaTeX math scanning, layout, and vector composition.
//!
//! Keeps [`papercraft_doc::TextItem`] and [`papercraft_doc::MathEquation`] schemas unchanged while
//! allowing normal prose to coexist seamlessly with inline (`$...$`, `\(...\)`) and display
//! (`$$...$$`, `\[...\]`) LaTeX formulas across canvas rendering, CPU PNG, SVG, and PDF exports.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::ops::Range;
use std::sync::Arc;

use papercraft_color::Color;
use papercraft_doc::{
    ListItemKind, MAX_IMAGE_SVG_BYTES, PageImage, TextAlignment, TextFont, TextItem, TextSpan,
    TextUrlSpan, normalize_text_spans, parse_list_line_prefix,
};

use crate::export::xml_escape;
use crate::math::{
    DEFAULT_MATH_FONT_SIZE_PT, DEFAULT_MATH_PADDING_PT, INLINE_MATH_PADDING_PT, MathRenderError,
    RenderedMathSvg, compile_math_svg_cached, validate_latex_input,
};
use crate::svg::{append_embedded_svg_item, collect_svg_ids, normalize_and_validate_svg};
use crate::{char_advance_width, text_font, text_font_variant};

/// Maximum number of inline or display math formulas parsed inside one text block.
pub const MAX_MIXED_MATH_SEGMENTS: usize = 64;

const SVG_EM_PX: f64 = DEFAULT_MATH_FONT_SIZE_PT * (96.0 / 72.0);
const MIXED_MODAL_BASE_PT: f32 = 18.0;
const MIXED_MODAL_DISPLAY_PT: f32 = 22.0;

/// Kind of segment inside mixed normal-text + LaTeX source strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MixedMathSegmentKind {
    PlainText,
    InlineMath,
    DisplayMath,
}

/// Contiguous byte range covering either plain prose or a delimited LaTeX math span.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MixedMathSegment {
    pub kind: MixedMathSegmentKind,
    pub range: Range<usize>,
    pub inner_range: Range<usize>,
}

/// Positioned plain-text run within a mixed text + math layout line.
#[derive(Clone, Debug, PartialEq)]
pub struct MixedTextRun {
    pub text: String,
    pub x: f64,
    pub width: f64,
    pub font: TextFont,
    pub size: f32,
    pub color: Color,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub highlight: Option<Color>,
    pub is_link: bool,
}

/// Positioned compiled vector formula within a mixed text + math layout line.
#[derive(Clone, Debug, PartialEq)]
pub struct MixedMathBox {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub baseline_from_top: f64,
    pub display_mode: bool,
    pub color: Color,
    pub svg: Arc<RenderedMathSvg>,
}

/// One element positioned on a mixed layout line.
#[derive(Clone, Debug, PartialEq)]
pub enum MixedLineItem {
    Text(MixedTextRun),
    Math(MixedMathBox),
}

/// Single wrapped or display-equation line inside a [`MixedTextLayout`].
#[derive(Clone, Debug, PartialEq)]
pub struct MixedLayoutLine {
    pub y_top: f64,
    pub baseline_y: f64,
    pub height: f64,
    pub width: f64,
    pub list_kind: Option<ListItemKind>,
    pub paragraph_index: usize,
    pub base_size: f32,
    pub indent_x: f64,
    pub items: Vec<MixedLineItem>,
}

/// Complete mixed text + LaTeX layout in unrotated page coordinates relative to `(item.x, item.y)`.
#[derive(Clone, Debug, PartialEq)]
pub struct MixedTextLayout {
    pub lines: Vec<MixedLayoutLine>,
    pub content_width: f64,
    pub total_height: f64,
    pub math_count: usize,
}

/// Fast ASCII check before invoking [`scan_mixed_math_segments`].
#[must_use]
pub fn text_has_mixed_math_delimiters(text: &str) -> bool {
    text.contains('$') || text.contains(r"\(") || text.contains(r"\[")
}

/// Scans `text` into contiguous UTF-8 segments of [`MixedMathSegmentKind::PlainText`],
/// [`MixedMathSegmentKind::InlineMath`], and [`MixedMathSegmentKind::DisplayMath`].
///
/// Enforces strict currency heuristics for single `$...$` delimiters (`$5 and $10`, `R$50`,
/// `$100$`, and cross-line `$` signs stay literal text).
#[must_use]
pub fn scan_mixed_math_segments(text: &str) -> Vec<MixedMathSegment> {
    if text.is_empty() {
        return Vec::new();
    }
    let bytes = text.as_bytes();
    let mut out: Vec<MixedMathSegment> = Vec::new();
    let mut plain_start = 0usize;
    let mut math_count = 0usize;
    let mut i = 0usize;

    while i < bytes.len() {
        if math_count < MAX_MIXED_MATH_SEGMENTS
            && !is_escaped_at(bytes, i)
            && let Some((kind, end, inner_range)) = try_match_delimited_math(text, bytes, i)
        {
            push_plain_segment(&mut out, plain_start, i);
            out.push(MixedMathSegment {
                kind,
                range: i..end,
                inner_range,
            });
            math_count += 1;
            plain_start = end;
            i = end;
            continue;
        }
        i += utf8_char_len(bytes, i);
    }
    push_plain_segment(&mut out, plain_start, bytes.len());
    out
}

fn utf8_char_len(bytes: &[u8], idx: usize) -> usize {
    let Some(&b) = bytes.get(idx) else {
        return 1;
    };
    if b < 0x80 {
        1
    } else if b < 0xE0 {
        2.min(bytes.len().saturating_sub(idx)).max(1)
    } else if b < 0xF0 {
        3.min(bytes.len().saturating_sub(idx)).max(1)
    } else {
        4.min(bytes.len().saturating_sub(idx)).max(1)
    }
}

fn is_escaped_at(bytes: &[u8], idx: usize) -> bool {
    let mut count = 0usize;
    let mut cur = idx;
    while cur > 0 {
        cur -= 1;
        if bytes[cur] == b'\\' {
            count += 1;
        } else {
            break;
        }
    }
    !count.is_multiple_of(2)
}

fn push_plain_segment(out: &mut Vec<MixedMathSegment>, start: usize, end: usize) {
    if start >= end {
        return;
    }
    if let Some(last) = out.last_mut()
        && last.kind == MixedMathSegmentKind::PlainText
        && last.range.end == start
    {
        last.range.end = end;
        last.inner_range.end = end;
        return;
    }
    out.push(MixedMathSegment {
        kind: MixedMathSegmentKind::PlainText,
        range: start..end,
        inner_range: start..end,
    });
}

fn try_match_delimited_math(
    text: &str,
    bytes: &[u8],
    start: usize,
) -> Option<(MixedMathSegmentKind, usize, Range<usize>)> {
    let rest = &text[start..];
    if rest.starts_with("$$") {
        let close = find_unescaped_marker(text, bytes, start + 2, "$$")?;
        let inner = start + 2..close;
        return (!text[inner.clone()].trim().is_empty()).then_some((
            MixedMathSegmentKind::DisplayMath,
            close + 2,
            inner,
        ));
    }
    if rest.starts_with(r"\[") {
        let close = find_unescaped_marker(text, bytes, start + 2, r"\]")?;
        let inner = start + 2..close;
        return (!text[inner.clone()].trim().is_empty()).then_some((
            MixedMathSegmentKind::DisplayMath,
            close + 2,
            inner,
        ));
    }
    if rest.starts_with(r"\(") {
        let close = find_unescaped_marker(text, bytes, start + 2, r"\)")?;
        let inner = start + 2..close;
        return (!text[inner.clone()].trim().is_empty()).then_some((
            MixedMathSegmentKind::InlineMath,
            close + 2,
            inner,
        ));
    }
    if rest.starts_with('$') {
        return try_match_single_dollar(text, bytes, start);
    }
    None
}

fn find_unescaped_marker(text: &str, bytes: &[u8], from: usize, marker: &str) -> Option<usize> {
    let mut search = from;
    while search <= text.len() {
        let rel = text[search..].find(marker)?;
        let pos = search + rel;
        if !is_escaped_at(bytes, pos) {
            return Some(pos);
        }
        search = pos + 1;
    }
    None
}

fn try_match_single_dollar(
    text: &str,
    bytes: &[u8],
    start: usize,
) -> Option<(MixedMathSegmentKind, usize, Range<usize>)> {
    if text[..start]
        .chars()
        .next_back()
        .is_some_and(char::is_alphanumeric)
    {
        return None;
    }
    let after_open = text[start + 1..].chars().next()?;
    if after_open.is_whitespace() || after_open == '$' {
        return None;
    }
    let mut i = start + 1;
    while i < bytes.len() {
        let b = bytes[i];
        if matches!(b, b'\n' | b'\r') {
            return None;
        }
        if b == b'$' && !is_escaped_at(bytes, i) {
            if bytes.get(i + 1) == Some(&b'$') {
                return None;
            }
            let before_close = text[start + 1..i].chars().next_back();
            let after_close = text[i + 1..].chars().next();
            let valid_edges = before_close.is_some_and(|ch| !ch.is_whitespace())
                && after_close.is_none_or(|ch| !ch.is_ascii_digit());
            if !valid_edges {
                return None;
            }
            let inner_slice = &text[start + 1..i];
            if !inner_slice.trim().is_empty() && looks_like_inline_math_body(inner_slice) {
                return Some((MixedMathSegmentKind::InlineMath, i + 1, start + 1..i));
            }
            return None;
        }
        i += utf8_char_len(bytes, i);
    }
    None
}

fn looks_like_inline_math_body(inner: &str) -> bool {
    inner.chars().any(|ch| {
        ch.is_ascii_alphabetic()
            || matches!(
                ch,
                '\\' | '^' | '_' | '=' | '+' | '-' | '*' | '/' | '<' | '>'
            )
    })
}

#[derive(Clone, Copy)]
struct SpanStyle {
    font: TextFont,
    size: f32,
    color: Color,
    bold: bool,
    italic: bool,
    underline: bool,
    highlight: Option<Color>,
    is_link: bool,
}

#[derive(Clone)]
struct InlineTextToken {
    text: String,
    width: f64,
    is_ws: bool,
    style: SpanStyle,
}

#[derive(Clone)]
enum InlineAtom {
    Text(InlineTextToken),
    Math {
        box_w: f64,
        box_h: f64,
        baseline_from_top: f64,
        color: Color,
        svg: Arc<RenderedMathSvg>,
    },
}

impl InlineAtom {
    fn width(&self) -> f64 {
        match self {
            Self::Text(tok) => tok.width,
            Self::Math { box_w, .. } => *box_w,
        }
    }

    fn is_ws(&self) -> bool {
        matches!(self, Self::Text(tok) if tok.is_ws)
    }
}

struct CompiledSegment {
    kind: MixedMathSegmentKind,
    range: Range<usize>,
    svg: Option<Arc<RenderedMathSvg>>,
    style: SpanStyle,
}

struct StyleResolver<'a> {
    item: &'a TextItem,
    spans: &'a [TextSpan],
    links: &'a [TextUrlSpan],
    base_color: Color,
    resolve_color: &'a dyn Fn(Color) -> Color,
}

impl StyleResolver<'_> {
    fn style_at(&self, byte_pos: usize) -> SpanStyle {
        let mut bold = false;
        let mut italic = false;
        let mut underline = self
            .links
            .iter()
            .any(|l| byte_pos >= l.byte_start && byte_pos < l.byte_end);
        let is_link = underline;
        let mut highlight = None;
        let mut font = None;
        let mut size = None;
        let mut color = None;

        for sp in self.spans {
            if sp.start <= byte_pos && byte_pos < sp.end {
                bold |= sp.bold;
                italic |= sp.italic;
                underline |= sp.underline;
                if sp.highlight.is_some() {
                    highlight = sp.highlight;
                }
                if sp.font.is_some() {
                    font = sp.font;
                }
                if sp.size.is_some() {
                    size = sp.size;
                }
                if sp.color.is_some() {
                    color = sp.color;
                }
            }
        }
        let eff_color = color.map_or(self.base_color, |c| (self.resolve_color)(c.sanitized()));
        SpanStyle {
            font: font.unwrap_or(self.item.font),
            size: size.unwrap_or(self.item.size).clamp(6.0, 120.0),
            color: eff_color,
            bold,
            italic,
            underline,
            highlight: highlight.filter(|c| c.a > 0.0),
            is_link,
        }
    }

    fn next_boundary_after(&self, start: usize, end: usize) -> usize {
        let mut next = end;
        for sp in self.spans {
            if sp.start > start && sp.start < next {
                next = sp.start;
            }
            if sp.end > start && sp.end < next {
                next = sp.end;
            }
        }
        for ln in self.links {
            if ln.byte_start > start && ln.byte_start < next {
                next = ln.byte_start;
            }
            if ln.byte_end > start && ln.byte_end < next {
                next = ln.byte_end;
            }
        }
        next
    }
}

/// Computes the deterministic mixed text + LaTeX layout for `item`, or returns `None` when the
/// item contains no valid compiled LaTeX formulas (allowing callers to use the standard fast path).
pub fn layout_mixed_text_item(
    doc_width: u32,
    item: &TextItem,
    resolve_color: impl Fn(Color) -> Color,
) -> Option<MixedTextLayout> {
    if !text_has_mixed_math_delimiters(&item.text) {
        return None;
    }
    let clean = item.sanitized();
    let raw_segments = scan_mixed_math_segments(&clean.text);
    if !raw_segments
        .iter()
        .any(|s| s.kind != MixedMathSegmentKind::PlainText)
    {
        return None;
    }

    let base_font = text_font()?;
    let spans = normalize_text_spans(&clean.text, &clean.spans);
    let links = clean.resolved_links();
    let base_color = resolve_color(clean.color.sanitized());
    let resolver = StyleResolver {
        item: &clean,
        spans: &spans,
        links: &links,
        base_color,
        resolve_color: &resolve_color,
    };

    let (compiled, compiled_math_count) = compile_segments(&clean.text, &raw_segments, &resolver);
    if compiled_math_count == 0 {
        return None;
    }

    let max_width = clean.effective_max_width(doc_width);
    let gutter_w = f64::from((clean.size * 1.15).max(14.0));
    let mut builder = MixedLayoutBuilder {
        item: &clean,
        base_font,
        resolver: &resolver,
        max_width: f64::from(max_width),
        gutter_w,
        cur_y: 0.0,
        lines: Vec::new(),
        para_idx: 0,
        at_para_start: true,
        para_had_content: false,
        para_list_kind: None,
        para_skip_until: 0,
        pending: Vec::new(),
        pending_first_line: true,
        suppress_leading_ws_after_display: false,
    };

    builder.process_segments(&clean.text, &compiled);
    builder.finish(compiled_math_count)
}

fn compile_segments(
    text: &str,
    raw_segments: &[MixedMathSegment],
    resolver: &StyleResolver<'_>,
) -> (Vec<CompiledSegment>, usize) {
    let mut compiled = Vec::with_capacity(raw_segments.len());
    let mut count = 0usize;
    for seg in raw_segments {
        let style = resolver.style_at(seg.range.start);
        match seg.kind {
            MixedMathSegmentKind::PlainText => compiled.push(CompiledSegment {
                kind: MixedMathSegmentKind::PlainText,
                range: seg.range.clone(),
                svg: None,
                style,
            }),
            MixedMathSegmentKind::InlineMath | MixedMathSegmentKind::DisplayMath => {
                let display_mode = seg.kind == MixedMathSegmentKind::DisplayMath;
                let padding = if display_mode {
                    DEFAULT_MATH_PADDING_PT
                } else {
                    INLINE_MATH_PADDING_PT
                };
                let inner = text[seg.inner_range.clone()].trim();
                if let Ok(svg) = compile_math_svg_cached(inner, style.color, display_mode, padding)
                {
                    count += 1;
                    compiled.push(CompiledSegment {
                        kind: seg.kind,
                        range: seg.range.clone(),
                        svg: Some(svg),
                        style,
                    });
                } else {
                    compiled.push(CompiledSegment {
                        kind: MixedMathSegmentKind::PlainText,
                        range: seg.range.clone(),
                        svg: None,
                        style,
                    });
                }
            }
        }
    }
    (compiled, count)
}

struct MixedLayoutBuilder<'a> {
    item: &'a TextItem,
    base_font: &'a fontdue::Font,
    resolver: &'a StyleResolver<'a>,
    max_width: f64,
    gutter_w: f64,
    cur_y: f64,
    lines: Vec<MixedLayoutLine>,
    para_idx: usize,
    at_para_start: bool,
    para_had_content: bool,
    para_list_kind: Option<ListItemKind>,
    para_skip_until: usize,
    pending: Vec<InlineAtom>,
    pending_first_line: bool,
    suppress_leading_ws_after_display: bool,
}

impl<'a> MixedLayoutBuilder<'a> {
    fn current_avail_width(&self) -> f64 {
        let indent = if self.para_list_kind.is_some() {
            self.gutter_w
        } else {
            0.0
        };
        (self.max_width - indent).max(24.0)
    }

    fn process_segments(&mut self, text: &str, segments: &[CompiledSegment]) {
        for seg in segments {
            match seg.kind {
                MixedMathSegmentKind::PlainText => {
                    self.process_plain_range(text, seg.range.start, seg.range.end);
                }
                MixedMathSegmentKind::InlineMath => {
                    self.ensure_para_prefix(text, seg.range.start);
                    if let Some(svg) = &seg.svg {
                        let avail_w = self.current_avail_width();
                        let (bw, bh, bl) = scale_math_box(svg, seg.style.size, false, avail_w);
                        self.para_had_content = true;
                        self.suppress_leading_ws_after_display = false;
                        self.pending.push(InlineAtom::Math {
                            box_w: bw,
                            box_h: bh,
                            baseline_from_top: bl,
                            color: seg.style.color,
                            svg: Arc::clone(svg),
                        });
                    }
                }
                MixedMathSegmentKind::DisplayMath => {
                    self.ensure_para_prefix(text, seg.range.start);
                    if !self.pending.is_empty() {
                        self.flush_inline_atoms();
                    }
                    if let Some(svg) = &seg.svg {
                        self.push_display_math_line(svg, seg.style);
                        self.para_had_content = true;
                        self.suppress_leading_ws_after_display = true;
                    }
                }
            }
        }
        if !self.pending.is_empty() || !self.para_had_content {
            self.flush_inline_atoms();
        }
    }

    fn ensure_para_prefix(&mut self, text: &str, pos: usize) {
        if !self.at_para_start {
            return;
        }
        let para_end = text[pos..].find('\n').map_or(text.len(), |rel| pos + rel);
        let (kind, prefix_len) = parse_list_line_prefix(&text[pos..para_end]);
        self.para_list_kind = kind;
        self.para_skip_until = pos + prefix_len;
        self.at_para_start = false;
        self.pending_first_line = true;
    }

    fn process_plain_range(&mut self, text: &str, start: usize, end: usize) {
        let mut cur = start;
        while cur < end {
            self.ensure_para_prefix(text, cur);
            if cur < self.para_skip_until {
                cur = self.para_skip_until.min(end);
                continue;
            }
            if text.as_bytes()[cur] == b'\n' {
                if !self.pending.is_empty() || !self.para_had_content {
                    self.flush_inline_atoms();
                }
                self.para_idx += 1;
                self.at_para_start = true;
                self.para_had_content = false;
                self.para_list_kind = None;
                self.para_skip_until = 0;
                self.pending_first_line = true;
                self.suppress_leading_ws_after_display = false;
                cur += 1;
                continue;
            }
            let next_nl = text[cur..end].find('\n').map_or(end, |rel| cur + rel);
            let sub_end = self.resolver.next_boundary_after(cur, next_nl);
            let slice = &text[cur..sub_end];
            if !slice.is_empty() {
                let style = self.resolver.style_at(cur);
                self.push_plain_tokens(slice, style);
            }
            cur = sub_end;
        }
    }

    fn push_plain_tokens(&mut self, slice: &str, style: SpanStyle) {
        let rfont = text_font_variant(style.bold, style.italic).unwrap_or(self.base_font);
        let avail_w = self.current_avail_width();
        let mut i = 0usize;
        let bytes = slice.as_bytes();
        while i < bytes.len() {
            let ch = slice[i..].chars().next().unwrap_or(' ');
            let is_ws = ch.is_whitespace();
            let start = i;
            i += ch.len_utf8();
            while i < bytes.len() {
                let next = slice[i..].chars().next().unwrap_or(' ');
                if next.is_whitespace() != is_ws {
                    break;
                }
                i += next.len_utf8();
            }
            let chunk = &slice[start..i];
            if is_ws && self.suppress_leading_ws_after_display {
                self.suppress_leading_ws_after_display = false;
                continue;
            }
            self.suppress_leading_ws_after_display = false;
            self.para_had_content = true;
            if !is_ws {
                let full_w = measure_str_width(self.item, rfont, style.font, style.size, chunk);
                if full_w > avail_w && chunk.chars().count() > 1 {
                    for gch in chunk.chars() {
                        let s = gch.to_string();
                        let gw = measure_str_width(self.item, rfont, style.font, style.size, &s);
                        self.pending.push(InlineAtom::Text(InlineTextToken {
                            text: s,
                            width: gw,
                            is_ws: false,
                            style,
                        }));
                    }
                    continue;
                }
            }
            let w = measure_str_width(self.item, rfont, style.font, style.size, chunk);
            self.pending.push(InlineAtom::Text(InlineTextToken {
                text: chunk.to_string(),
                width: w,
                is_ws,
                style,
            }));
        }
    }

    fn push_display_math_line(&mut self, svg: &Arc<RenderedMathSvg>, style: SpanStyle) {
        let indent_w = if self.para_list_kind.is_some() {
            self.gutter_w
        } else {
            0.0
        };
        let avail_w = (self.max_width - indent_w).max(24.0);
        let (box_w, box_h, baseline_from_top) = scale_math_box(svg, style.size, true, avail_w);
        let v_pad = (f64::from(style.size) * 0.22).clamp(2.0, 8.0);
        let line_h = (box_h + 2.0 * v_pad).max(1.0);
        let x = indent_w;
        let y = self.cur_y + v_pad;
        let list_kind = if self.pending_first_line {
            self.para_list_kind
        } else {
            None
        };
        self.pending_first_line = false;
        self.lines.push(MixedLayoutLine {
            y_top: self.cur_y,
            baseline_y: y + baseline_from_top,
            height: line_h,
            width: box_w,
            list_kind,
            paragraph_index: self.para_idx,
            base_size: style.size,
            indent_x: indent_w,
            items: vec![MixedLineItem::Math(MixedMathBox {
                x,
                y,
                width: box_w,
                height: box_h,
                baseline_from_top,
                display_mode: true,
                color: style.color,
                svg: Arc::clone(svg),
            })],
        });
        self.cur_y += line_h;
    }

    fn flush_inline_atoms(&mut self) {
        let atoms = std::mem::take(&mut self.pending);
        let indent_w = if self.para_list_kind.is_some() {
            self.gutter_w
        } else {
            0.0
        };
        let avail_w = (self.max_width - indent_w).max(24.0);
        if atoms.is_empty() {
            self.emit_wrapped_line(Vec::new(), indent_w, avail_w);
            return;
        }

        let mut row: Vec<InlineAtom> = Vec::new();
        let mut row_w = 0.0_f64;
        for atom in atoms {
            let aw = atom.width();
            let would_overflow = !row.is_empty() && !atom.is_ws() && (row_w + aw) > avail_w;
            if would_overflow {
                while row.last().is_some_and(InlineAtom::is_ws) {
                    if let Some(removed) = row.pop() {
                        row_w = (row_w - removed.width()).max(0.0);
                    }
                }
                let finished = std::mem::take(&mut row);
                self.emit_wrapped_line(finished, indent_w, avail_w);
                row_w = 0.0;
                if atom.is_ws() {
                    continue;
                }
            }
            row_w += aw;
            row.push(atom);
        }
        while row.last().is_some_and(InlineAtom::is_ws) {
            row.pop();
        }
        self.emit_wrapped_line(row, indent_w, avail_w);
    }

    fn emit_wrapped_line(&mut self, atoms: Vec<InlineAtom>, indent_w: f64, avail_w: f64) {
        let base_size = self.item.size.clamp(6.0, 120.0);
        let mut line_max_size = base_size;
        let mut raw_width = 0.0_f64;
        for atom in &atoms {
            raw_width += atom.width();
            if let InlineAtom::Text(tok) = atom {
                line_max_size = line_max_size.max(tok.style.size);
            }
        }
        let line_spacing = self.item.line_spacing.clamp(0.8, 3.0);
        let text_ascent = f64::from(
            self.base_font
                .horizontal_line_metrics(line_max_size)
                .map_or(line_max_size * 0.85, |m| m.ascent),
        );
        let base_line_h = f64::from((line_max_size * line_spacing).max(1.0));
        let text_descent = (base_line_h - text_ascent).max(f64::from(line_max_size) * 0.22);

        let mut line_ascent = text_ascent;
        let mut line_descent = text_descent;
        for atom in &atoms {
            if let InlineAtom::Math {
                box_h,
                baseline_from_top,
                ..
            } = atom
            {
                line_ascent = line_ascent.max(*baseline_from_top + 1.0);
                let below = (*box_h - *baseline_from_top).max(0.0);
                line_descent = line_descent.max(below + 1.0);
            }
        }
        let line_height = (line_ascent + line_descent).max(base_line_h);
        let baseline_y = self.cur_y + line_ascent;

        let align_offset = match self.item.alignment {
            TextAlignment::Left => 0.0,
            TextAlignment::Center => ((avail_w - raw_width) * 0.5).max(0.0),
            TextAlignment::Right => (avail_w - raw_width).max(0.0),
        };
        let mut pen_x = indent_w + align_offset;
        let mut items: Vec<MixedLineItem> = Vec::with_capacity(atoms.len());
        for atom in atoms {
            match atom {
                InlineAtom::Text(tok) => {
                    if can_merge_text_run(items.last(), &tok)
                        && let Some(MixedLineItem::Text(prev)) = items.last_mut()
                    {
                        prev.text.push_str(&tok.text);
                        prev.width += tok.width;
                    } else {
                        items.push(MixedLineItem::Text(MixedTextRun {
                            text: tok.text,
                            x: pen_x,
                            width: tok.width,
                            font: tok.style.font,
                            size: tok.style.size,
                            color: tok.style.color,
                            bold: tok.style.bold,
                            italic: tok.style.italic,
                            underline: tok.style.underline,
                            highlight: tok.style.highlight,
                            is_link: tok.style.is_link,
                        }));
                    }
                    pen_x += tok.width;
                }
                InlineAtom::Math {
                    box_w,
                    box_h,
                    baseline_from_top,
                    color,
                    svg,
                } => {
                    items.push(MixedLineItem::Math(MixedMathBox {
                        x: pen_x,
                        y: baseline_y - baseline_from_top,
                        width: box_w,
                        height: box_h,
                        baseline_from_top,
                        display_mode: false,
                        color,
                        svg,
                    }));
                    pen_x += box_w;
                }
            }
        }

        let list_kind = if self.pending_first_line {
            self.para_list_kind
        } else {
            None
        };
        self.pending_first_line = false;
        self.lines.push(MixedLayoutLine {
            y_top: self.cur_y,
            baseline_y,
            height: line_height,
            width: raw_width,
            list_kind,
            paragraph_index: self.para_idx,
            base_size: line_max_size,
            indent_x: indent_w,
            items,
        });
        self.cur_y += line_height;
    }

    fn finish(mut self, math_count: usize) -> Option<MixedTextLayout> {
        let standalone_display_only = self.lines.len() == 1
            && self.lines[0].list_kind.is_none()
            && self.lines[0].items.len() == 1
            && matches!(
                self.lines[0].items[0],
                MixedLineItem::Math(ref mb) if mb.display_mode
            );
        if standalone_display_only
            && let Some(line0) = self.lines.first_mut()
            && let Some(MixedLineItem::Math(mb)) = line0.items.first_mut()
        {
            mb.y = 0.0;
            let bh = mb.height;
            let bl = mb.baseline_from_top;
            line0.y_top = 0.0;
            line0.baseline_y = bl;
            line0.height = bh;
            self.cur_y = bh;
        }

        let natural_width = self
            .lines
            .iter()
            .fold(0.0_f64, |acc, line| acc.max(line.indent_x + line.width));
        let target_box_w = if self.item.max_width.is_some() {
            self.max_width.max(natural_width)
        } else {
            natural_width
        };
        for line in &mut self.lines {
            if line.items.len() == 1
                && let MixedLineItem::Math(mb) = &mut line.items[0]
                && mb.display_mode
            {
                let avail = (target_box_w - line.indent_x).max(mb.width);
                mb.x = line.indent_x + ((avail - mb.width) * 0.5).max(0.0);
                line.width = mb.width;
            }
        }

        let base_line_h = f64::from(
            (self.item.size.clamp(6.0, 120.0) * self.item.line_spacing.clamp(0.8, 3.0)).max(1.0),
        );
        let mut content_width = 0.0_f64;
        for line in &self.lines {
            let line_right = line
                .items
                .iter()
                .fold(line.indent_x, |acc, elem| match elem {
                    MixedLineItem::Text(r) => acc.max(r.x + r.width),
                    MixedLineItem::Math(m) => acc.max(m.x + m.width),
                });
            content_width = content_width.max(line_right);
        }
        if self.item.max_width.is_some() || self.item.alignment != TextAlignment::Left {
            content_width = content_width.max(self.max_width);
        }
        let total_height = if standalone_display_only {
            self.cur_y.max(1.0)
        } else {
            self.cur_y.max(base_line_h)
        };
        Some(MixedTextLayout {
            lines: self.lines,
            content_width: content_width.max(12.0),
            total_height,
            math_count,
        })
    }
}

/// Computes the [`TextItem::size`] that renders a formula (or mixed prose + math block) inside a
/// `TextItem` at the exact visual scale of `rendered_width` relative to `intrinsic_width`.
#[must_use]
pub fn matching_text_size_for_math_scale(
    rendered_width: f64,
    intrinsic_width: f64,
    display_mode: bool,
    is_mixed_prose: bool,
) -> f32 {
    let scale = if rendered_width.is_finite()
        && intrinsic_width.is_finite()
        && rendered_width > 0.0
        && intrinsic_width > 0.0
    {
        (rendered_width / intrinsic_width).clamp(0.05, 8.0)
    } else {
        1.0
    };
    let raw = if is_mixed_prose {
        let base = if display_mode {
            MIXED_MODAL_DISPLAY_PT
        } else {
            MIXED_MODAL_BASE_PT
        };
        f64::from(base) * scale
    } else {
        let factor = if display_mode { 1.24 } else { 1.08 };
        scale * SVG_EM_PX / factor
    };
    (raw as f32).clamp(6.0, 120.0)
}

fn can_merge_text_run(last: Option<&MixedLineItem>, tok: &InlineTextToken) -> bool {
    let Some(MixedLineItem::Text(prev)) = last else {
        return false;
    };
    prev.font == tok.style.font
        && (prev.size - tok.style.size).abs() <= 0.01
        && prev.color == tok.style.color
        && prev.bold == tok.style.bold
        && prev.italic == tok.style.italic
        && prev.underline == tok.style.underline
        && prev.highlight == tok.style.highlight
        && prev.is_link == tok.style.is_link
}

fn scale_math_box(
    svg: &RenderedMathSvg,
    text_size: f32,
    display_mode: bool,
    avail_w: f64,
) -> (f64, f64, f64) {
    let factor = if display_mode { 1.24 } else { 1.08 };
    let mut scale = (f64::from(text_size.clamp(6.0, 120.0)) * factor / SVG_EM_PX).clamp(0.05, 8.0);
    let iw = svg.intrinsic_width.max(1.0);
    let ih = svg.intrinsic_height.max(1.0);
    if iw * scale > avail_w.max(24.0) {
        scale = (avail_w.max(24.0) / iw).max(0.05);
    }
    let w = (iw * scale).max(1.0);
    let h = (ih * scale).max(1.0);
    let bl = (svg.baseline_from_top * scale).clamp(0.0, h);
    (w, h, bl)
}

fn measure_str_width(
    item: &TextItem,
    rfont: &fontdue::Font,
    font_kind: TextFont,
    size: f32,
    text: &str,
) -> f64 {
    let mut w = 0.0_f64;
    for ch in text.chars() {
        let repeats = if ch == '\t' { 4 } else { 1 };
        let gch = if ch == '\t' { ' ' } else { ch };
        let adv = char_advance_width(rfont, gch, item, font_kind, size);
        w += f64::from(repeats) * f64::from(adv);
    }
    w
}

/// Renders mixed normal text and delimited LaTeX equations into a single self-contained SVG block.
///
/// Propagates RaTeX parse/validation errors for every delimited formula so live editing inside the
/// equation modal continues reporting accurate diagnostics.
pub(crate) fn render_mixed_text_math_svg(
    raw: &str,
    color: Color,
    display_mode: bool,
) -> Result<RenderedMathSvg, MathRenderError> {
    let trimmed = validate_latex_input(raw)?;
    let segments = scan_mixed_math_segments(trimmed);
    for seg in &segments {
        if matches!(
            seg.kind,
            MixedMathSegmentKind::InlineMath | MixedMathSegmentKind::DisplayMath
        ) {
            let is_disp = seg.kind == MixedMathSegmentKind::DisplayMath;
            let padding = if is_disp {
                DEFAULT_MATH_PADDING_PT
            } else {
                INLINE_MATH_PADDING_PT
            };
            let inner = trimmed[seg.inner_range.clone()].trim();
            let _ = compile_math_svg_cached(inner, color, is_disp, padding)?;
        }
    }

    let size = if display_mode {
        MIXED_MODAL_DISPLAY_PT
    } else {
        MIXED_MODAL_BASE_PT
    };
    let synthetic = TextItem {
        text: trimmed.to_string(),
        size,
        color: color.sanitized(),
        max_width: Some(580.0),
        line_spacing: 1.35,
        ..TextItem::default()
    };
    let layout = layout_mixed_text_item(640, &synthetic, |c| c).ok_or_else(|| {
        MathRenderError::ParseFailed("Could not typeset any LaTeX math segments.".to_string())
    })?;

    let pad = 8.0_f64;
    let total_w = (layout.content_width + 2.0 * pad).max(24.0);
    let total_h = (layout.total_height + 2.0 * pad).max(24.0);
    let mut svg = String::with_capacity(2048);
    let _ = writeln!(
        svg,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{total_w:.2}\" height=\"{total_h:.2}\" viewBox=\"0 0 {total_w:.2} {total_h:.2}\">"
    );

    let mut scope_idx = 0usize;
    for line in &layout.lines {
        for elem in &line.items {
            match elem {
                MixedLineItem::Text(run) => {
                    if run.text.is_empty() || run.text.chars().all(char::is_whitespace) {
                        continue;
                    }
                    let [r, g, b, _] = run.color.to_rgba8();
                    let opacity = if run.color.a < 0.995 {
                        format!(" fill-opacity=\"{:.3}\"", run.color.a)
                    } else {
                        String::new()
                    };
                    let weight = if run.bold { " font-weight=\"700\"" } else { "" };
                    let style = if run.italic {
                        " font-style=\"italic\""
                    } else {
                        ""
                    };
                    let _ = writeln!(
                        svg,
                        "  <text x=\"{:.2}\" y=\"{:.2}\" font-family=\"Roboto, sans-serif\" font-size=\"{:.2}\" fill=\"#{r:02X}{g:02X}{b:02X}\"{opacity}{weight}{style} xml:space=\"preserve\">{}</text>",
                        pad + run.x,
                        pad + line.baseline_y,
                        run.size,
                        xml_escape(&run.text),
                    );
                }
                MixedLineItem::Math(mb) => {
                    let mut ids = HashSet::new();
                    if let Ok(raw_svg) = std::str::from_utf8(&mb.svg.svg_bytes) {
                        collect_svg_ids(raw_svg, &mut ids);
                    }
                    let embedded = PageImage {
                        x: pad + mb.x,
                        y: pad + mb.y,
                        width: mb.width,
                        height: mb.height,
                        angle_degrees: 0.0,
                        pixel_width: mb.svg.intrinsic_width.round().max(1.0) as u32,
                        pixel_height: mb.svg.intrinsic_height.round().max(1.0) as u32,
                        svg_bytes: Arc::new(mb.svg.svg_bytes.clone()),
                        ..PageImage::default()
                    };
                    let _ = append_embedded_svg_item(&mut svg, &embedded, &ids, scope_idx);
                    scope_idx += 1;
                }
            }
        }
    }
    svg.push_str("</svg>");

    let info = normalize_and_validate_svg(&svg.into_bytes(), MAX_IMAGE_SVG_BYTES)
        .map_err(|err| MathRenderError::RenderFailed(format!("Generated SVG invalid: {err}")))?;
    let first_baseline = layout
        .lines
        .first()
        .map_or(info.intrinsic_height * 0.8, |l| pad + l.baseline_y);
    Ok(RenderedMathSvg {
        svg_bytes: info.svg_bytes,
        intrinsic_width: info.intrinsic_width,
        intrinsic_height: info.intrinsic_height,
        baseline_from_top: first_baseline.clamp(0.0, info.intrinsic_height),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::export::{export_notebook_pdf, render_document_svg};
    use crate::math::render_math_equation;
    use crate::render_document;
    use papercraft_doc::Document;

    const SCREENSHOT_MIXED_PT: &str = "Ao modelar o traço livre de uma caneta digital em um canvas vetorial, cada ponto capturado pelo sensor possui coordenadas espaciais $(x, y)$ e um nível de pressão $p \\in [0, 1]$. Para transformar essa sequência bruta de pontos em uma curva suave sem perder a naturalidade da escrita, costumamos aplicar uma interpolação de Bézier cúbica definida por:\n\n$$B(t) = (1 - t)^3 P_0 + 3(1 - t)^2 t P_1 + 3(1 - t) t^2 P_2 + t^3 P_3, \\quad t \\in [0, 1]$$\n\nAlém da geometria da curva, a espessura dinâmica do traço $w(p)$ varia de acordo com a pressão exercida na tela, seguindo uma relação não linear como $w(p) = w_{\\min} + (w_{\\max} - w_{\\min}) \\cdot p^\\gamma$, onde o expoente $\\gamma \\approx 1.4$ ajuda a evitar que traços leves fiquem grossos demais logo no início do contato.\n\nPor fim, antes de enviar os dados para renderização na GPU ou sincronização na rede, aplicamos um filtro de simplificação de distância euclidiana para descartar pontos redundantes sempre que $\\sqrt{(x_2 - x_1)^2 + (y_2 - y_1)^2} < \\epsilon$, mantendo a latência baixa e o arquivo leve.";

    #[test]
    fn scanner_detects_inline_display_brackets_and_skips_currency_and_escaped_dollars() {
        let segs = scan_mixed_math_segments(SCREENSHOT_MIXED_PT);
        let math_segs: Vec<&MixedMathSegment> = segs
            .iter()
            .filter(|s| s.kind != MixedMathSegmentKind::PlainText)
            .collect();
        assert_eq!(math_segs.len(), 7);
        assert_eq!(math_segs[0].kind, MixedMathSegmentKind::InlineMath);
        assert_eq!(
            &SCREENSHOT_MIXED_PT[math_segs[0].inner_range.clone()],
            "(x, y)"
        );
        assert_eq!(math_segs[2].kind, MixedMathSegmentKind::DisplayMath);
        assert!(
            SCREENSHOT_MIXED_PT[math_segs[2].inner_range.clone()].starts_with("B(t) = (1 - t)^3")
        );

        let bracketed = r"Inline \(a + b\) and block:\[\frac{1}{2}\] done.";
        let bsegs = scan_mixed_math_segments(bracketed);
        let bmath: Vec<&MixedMathSegment> = bsegs
            .iter()
            .filter(|s| s.kind != MixedMathSegmentKind::PlainText)
            .collect();
        assert_eq!(bmath.len(), 2);
        assert_eq!(bmath[0].kind, MixedMathSegmentKind::InlineMath);
        assert_eq!(bmath[1].kind, MixedMathSegmentKind::DisplayMath);

        // Contiguous byte coverage invariant.
        let mut covered = 0usize;
        for seg in &segs {
            assert_eq!(seg.range.start, covered);
            covered = seg.range.end;
        }
        assert_eq!(covered, SCREENSHOT_MIXED_PT.len());

        // Currency and non-math literals must remain plain text.
        for literal in [
            "Prices are $5 and $10 today.",
            "Compare $5+$10 or R$50 e R$ 100.",
            "Costs $100$ or US$25 and 10$ to 20$.",
            r"Escaped \$x + y\$ should not render.",
            "Single unclosed $x without end",
            "Multiline $x\ny$ across line break",
        ] {
            let s = scan_mixed_math_segments(literal);
            assert!(
                s.iter()
                    .all(|seg| seg.kind == MixedMathSegmentKind::PlainText),
                "unexpected math segment in literal {literal:?}: {s:?}"
            );
        }
    }

    #[test]
    fn mixed_text_layout_aligns_baselines_wraps_cleanly_and_falls_back_on_invalid_formula() {
        let item = TextItem {
            x: 80.0,
            y: 90.0,
            text: SCREENSHOT_MIXED_PT.to_string(),
            size: 16.0,
            max_width: Some(520.0),
            line_spacing: 1.35,
            ..TextItem::default()
        };
        let layout = layout_mixed_text_item(794, &item, |c| c).expect("mixed layout succeeds");
        assert_eq!(layout.math_count, 7);
        assert!(layout.content_width >= 520.0);
        assert!(layout.total_height > 200.0);

        for line in &layout.lines {
            for elem in &line.items {
                if let MixedLineItem::Math(mb) = elem
                    && !mb.display_mode
                {
                    let aligned_baseline = mb.y + mb.baseline_from_top;
                    assert!(
                        (aligned_baseline - line.baseline_y).abs() < 1e-4,
                        "inline math baseline mismatch: {aligned_baseline} vs {}",
                        line.baseline_y
                    );
                }
            }
        }

        let invalid_and_valid = TextItem {
            text: r"Ok $x^2$ and broken $\unknownmacro{$ end".to_string(),
            ..TextItem::default()
        };
        let partial = layout_mixed_text_item(794, &invalid_and_valid, |c| c)
            .expect("valid sibling keeps mixed layout");
        assert_eq!(partial.math_count, 1);
        let rejoined: String = partial
            .lines
            .iter()
            .flat_map(|l| l.items.iter())
            .filter_map(|elem| match elem {
                MixedLineItem::Text(r) => Some(r.text.as_str()),
                MixedLineItem::Math(_) => None,
            })
            .collect();
        assert!(rejoined.contains(r"$\unknownmacro{$"));
    }

    #[test]
    fn render_math_equation_supports_delimited_and_mixed_prose_and_propagates_errors() {
        let single_delim =
            render_math_equation(r"$$ \frac{a}{b} $$", Color::BLACK, true).expect("delimited");
        assert!(single_delim.intrinsic_width > 4.0 && single_delim.intrinsic_height > 4.0);

        let mixed_svg = render_math_equation(
            SCREENSHOT_MIXED_PT,
            Color::from_rgba8(29, 78, 216, 255),
            true,
        )
        .expect("mixed prose + math compiles in equation modal");
        assert!(mixed_svg.intrinsic_width > 100.0 && mixed_svg.intrinsic_height > 80.0);
        let tree = crate::svg::parse_svg_tree(&mixed_svg.svg_bytes).expect("valid SVG");
        assert!(crate::svg::tree_is_pdf_vector_compatible(&tree));

        let err = render_math_equation(r"Texto com erro $\frac{1$", Color::BLACK, true)
            .expect_err("invalid nested formula reports error");
        assert!(matches!(err, MathRenderError::ParseFailed(_)));
    }

    #[test]
    fn mixed_text_exports_cleanly_to_cpu_png_svg_and_pure_vector_pdf() {
        let mut doc = Document::new(794, 1123);
        doc.texts.push(Arc::new(TextItem {
            x: 64.0,
            y: 72.0,
            angle_degrees: 3.0,
            text: SCREENSHOT_MIXED_PT.to_string(),
            size: 16.0,
            color: Color::from_rgba8(29, 78, 216, 255),
            max_width: Some(540.0),
            line_spacing: 1.35,
            ..TextItem::default()
        }));
        doc.sync_active_to_pages();

        let pdf = export_notebook_pdf(&doc);
        let pdf_text = String::from_utf8_lossy(&pdf);
        assert!(pdf.starts_with(b"%PDF-1.4"));
        assert!(
            !pdf_text.contains("/Subtype /Image"),
            "mixed text + math must export as pure PDF vector paths without raster fallback"
        );
        let inflated = decompress_pdf_streams(&pdf);
        assert!(
            inflated.contains("Ao modelar"),
            "expected mixed text content inside PDF content stream"
        );
        assert!(
            inflated.contains(" c ") || inflated.contains("re W n"),
            "expected vector path operators inside PDF content stream"
        );

        let svg = render_document_svg(&doc);
        assert!(svg.contains("<svg"));
        assert!(
            svg.matches("<svg").count() >= 8,
            "expected root svg plus all 7 embedded mixed formula svgs"
        );
        assert!(svg.contains("<path"));
        assert!(svg.contains("Ao modelar"));
        assert!(!svg.contains("data:image/png;base64,"));

        let surface = render_document(&doc, None);
        let png = surface.encode_png().expect("png encodes");
        assert!(!png.is_empty());
    }

    #[test]
    fn standalone_display_math_text_item_matches_tight_bounds_without_horizontal_offset() {
        let latex = r"\int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}";
        let rendered =
            render_math_equation(latex, Color::BLACK, true).expect("render display math");
        let matched_size = matching_text_size_for_math_scale(
            rendered.intrinsic_width,
            rendered.intrinsic_width,
            true,
            false,
        );
        let item = TextItem {
            x: 100.0,
            y: 120.0,
            text: format!("$${latex}$$"),
            size: matched_size,
            max_width: None,
            ..TextItem::default()
        };
        let tight =
            layout_mixed_text_item(794, &item, |c| c).expect("layout standalone display math");
        assert_eq!(tight.lines.len(), 1);
        let MixedLineItem::Math(mb) = &tight.lines[0].items[0] else {
            panic!("expected math item");
        };
        assert!(mb.x.abs() < 1e-4, "expected tight x=0, got {}", mb.x);
        assert!(mb.y.abs() < 1e-4, "expected tight y=0, got {}", mb.y);
        assert!(
            (tight.content_width - rendered.intrinsic_width).abs() < 1.0,
            "expected tight width {}, got {}",
            rendered.intrinsic_width,
            tight.content_width
        );
        assert!(
            (tight.total_height - rendered.intrinsic_height).abs() < 1.0,
            "expected tight height {}, got {}",
            rendered.intrinsic_height,
            tight.total_height
        );

        // Multi-paragraph mixed text without max_width still centers $$...$$ inside natural prose width.
        let mixed_item = TextItem {
            text: SCREENSHOT_MIXED_PT.to_string(),
            size: 16.0,
            max_width: None,
            line_spacing: 1.35,
            ..TextItem::default()
        };
        let mixed_layout = layout_mixed_text_item(794, &mixed_item, |c| c).expect("mixed layout");
        let disp_box = mixed_layout
            .lines
            .iter()
            .flat_map(|l| l.items.iter())
            .find_map(|elem| match elem {
                MixedLineItem::Math(mb) if mb.display_mode => Some(mb),
                _ => None,
            })
            .expect("display equation inside mixed prose");
        assert!(
            disp_box.x > 10.0,
            "expected display math inside prose to center horizontally, got x={}",
            disp_box.x
        );
    }

    fn decompress_pdf_streams(pdf: &[u8]) -> String {
        use std::io::Read as _;
        let mut out = String::new();
        let mut pos = 0usize;
        while let Some(rel) = pdf[pos..].windows(6).position(|w| w == b"stream") {
            let mut s = pos + rel + 6;
            if pdf.get(s) == Some(&b'\r') {
                s += 1;
            }
            if pdf.get(s) == Some(&b'\n') {
                s += 1;
            }
            let Some(end_rel) = pdf[s..].windows(9).position(|w| w == b"endstream") else {
                break;
            };
            let stream_bytes = &pdf[s..s + end_rel];
            let mut dec = flate2::read::ZlibDecoder::new(stream_bytes);
            let mut text = String::new();
            if dec.read_to_string(&mut text).is_ok() {
                out.push_str(&text);
            } else {
                out.push_str(&String::from_utf8_lossy(stream_bytes));
            }
            pos = s + end_rel + 9;
        }
        out
    }
}
