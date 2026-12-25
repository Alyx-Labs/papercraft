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
    ListItemKind, MAX_IMAGE_SVG_BYTES, MAX_TEXT_SIZE, MIN_TEXT_SIZE, TextAlignment, TextFont,
    TextItem, TextSpan, TextUrlSpan, normalize_text_spans, parse_list_line_prefix,
};

use crate::export::xml_escape;
use crate::math::{
    DEFAULT_MATH_FONT_SIZE_PT, DEFAULT_MATH_PADDING_PT, INLINE_MATH_PADDING_PT, MathRenderError,
    RenderedMathSvg, compile_math_svg_cached, validate_raw_latex_bounds,
};
use crate::svg::{append_embedded_svg_box, collect_svg_ids, normalize_and_validate_svg};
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

/// Contiguous byte range covering either plain prose or a delimited LaTeX / `mhchem` span.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MixedMathSegment {
    pub kind: MixedMathSegmentKind,
    pub range: Range<usize>,
    pub inner_range: Range<usize>,
    pub is_chemistry: bool,
}

/// Positioned plain-text run within a mixed text + math layout line.
#[derive(Clone, Debug, PartialEq)]
pub struct MixedTextRun {
    pub text: String,
    pub x: f64,
    pub width: f64,
    pub font: TextFont,
    pub font_family: Option<String>,
    pub size: f32,
    pub color: Color,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub highlight: Option<Color>,
    pub is_link: bool,
    pub link_index: Option<usize>,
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
    pub is_chemistry: bool,
    pub color: Color,
    pub text_size: f32,
    pub underline: bool,
    pub highlight: Option<Color>,
    pub is_link: bool,
    pub link_index: Option<usize>,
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
    text.contains('$') || text.contains('\\') || text.contains("```")
}

/// Returns `true` when `inner` contains an unescaped `\ce{...}` or `\pu{...}` `mhchem` command.
#[must_use]
pub fn is_mhchem_formula(inner: &str) -> bool {
    let bytes = inner.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' && !is_escaped_at(bytes, i) {
            let cmd_offset = if bytes.get(i + 1) == Some(&b'\\') {
                2
            } else {
                1
            };
            let rest = &inner[i + cmd_offset..];
            if (rest.starts_with("ce") || rest.starts_with("pu"))
                && bytes
                    .get(i + cmd_offset + 2)
                    .is_none_or(|b| !b.is_ascii_alphabetic())
            {
                let mut j = i + cmd_offset + 2;
                while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
                    j += 1;
                }
                if bytes.get(j) == Some(&b'{') {
                    return true;
                }
            }
        }
        i += utf8_char_len(bytes, i);
    }
    false
}

/// Scans `text` into contiguous UTF-8 segments of [`MixedMathSegmentKind::PlainText`],
/// [`MixedMathSegmentKind::InlineMath`], and [`MixedMathSegmentKind::DisplayMath`].
///
/// Recognizes delimited math (`$...$`, `$$...$$`, `\(...\)`, `\[...\]`, and double-escaped
/// `\\(...\\)` / `\\[...\\]`), embedded or standalone fenced math blocks
/// (```` ```latex ```` / ```` ```tex ```` / ```` ```math ```` / ```` ```mhchem ```` / ```` ```chem ````),
/// standalone bare LaTeX equations, and inline/bare `mhchem` (`\ce{...}`, `\pu{...}`), while
/// preserving currency and non-math code blocks as literal plain text.
#[must_use]
pub fn scan_mixed_math_segments(text: &str) -> Vec<MixedMathSegment> {
    if text.is_empty() {
        return Vec::new();
    }
    if !text.contains('$')
        && !text.contains(r"\(")
        && !text.contains(r"\[")
        && !text.contains("```")
        && let Some((range, is_chem)) = try_match_standalone_bare_latex(text)
    {
        let mut out = Vec::with_capacity(3);
        let end = range.end;
        push_plain_segment(&mut out, 0, range.start);
        out.push(MixedMathSegment {
            kind: MixedMathSegmentKind::DisplayMath,
            range: range.clone(),
            inner_range: range,
            is_chemistry: is_chem,
        });
        push_plain_segment(&mut out, end, text.len());
        return out;
    }

    let bytes = text.as_bytes();
    let mut out: Vec<MixedMathSegment> = Vec::new();
    let mut plain_start = 0usize;
    let mut math_count = 0usize;
    let mut i = 0usize;

    while i < bytes.len() {
        if math_count < MAX_MIXED_MATH_SEGMENTS && (i == 0 || bytes[i - 1] == b'\n') {
            match try_match_fenced_math(text, i) {
                Some(FencedBlockMatch::Math {
                    fence_start,
                    fence_end,
                    inner_range,
                }) => {
                    let is_chemistry = is_mhchem_formula(&text[inner_range.clone()]);
                    push_plain_segment(&mut out, plain_start, fence_start);
                    out.push(MixedMathSegment {
                        kind: MixedMathSegmentKind::DisplayMath,
                        range: fence_start..fence_end,
                        inner_range,
                        is_chemistry,
                    });
                    math_count += 1;
                    plain_start = fence_end;
                    i = fence_end;
                    continue;
                }
                Some(FencedBlockMatch::SkipPlain(fence_end)) => {
                    i = fence_end;
                    continue;
                }
                None => {}
            }
        }
        if math_count < MAX_MIXED_MATH_SEGMENTS && !is_escaped_at(bytes, i) {
            if let Some((kind, end, inner_range)) = try_match_delimited_math(text, bytes, i) {
                let is_chemistry = is_mhchem_formula(&text[inner_range.clone()]);
                push_plain_segment(&mut out, plain_start, i);
                out.push(MixedMathSegment {
                    kind,
                    range: i..end,
                    inner_range,
                    is_chemistry,
                });
                math_count += 1;
                plain_start = end;
                i = end;
                continue;
            }
            if let Some((kind, end, inner_range, is_chemistry)) =
                try_match_bare_mhchem(text, bytes, i)
            {
                push_plain_segment(&mut out, plain_start, i);
                out.push(MixedMathSegment {
                    kind,
                    range: i..end,
                    inner_range,
                    is_chemistry,
                });
                math_count += 1;
                plain_start = end;
                i = end;
                continue;
            }
        }
        i += utf8_char_len(bytes, i);
    }
    push_plain_segment(&mut out, plain_start, bytes.len());
    out
}

fn try_match_standalone_bare_latex(text: &str) -> Option<(Range<usize>, bool)> {
    let range = trimmed_web_range(text, 0, text.len());
    if range.start >= range.end {
        return None;
    }
    let trimmed = &text[range.clone()];
    if parse_list_line_prefix(trimmed).0.is_none()
        && !crate::math::looks_like_non_math_text(trimmed)
        && crate::math::has_recognized_math_command(trimmed)
        && !crate::math::has_bare_prose_words(trimmed)
    {
        return Some((range, is_mhchem_formula(trimmed)));
    }
    None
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
        is_chemistry: false,
    });
}

enum FencedBlockMatch {
    Math {
        fence_start: usize,
        fence_end: usize,
        inner_range: Range<usize>,
    },
    SkipPlain(usize),
}

fn is_web_ws_or_invisible(ch: char) -> bool {
    ch.is_whitespace()
        || matches!(
            ch,
            '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{FEFF}' | '\u{00AD}'
        )
}

fn trim_web_ws(s: &str) -> &str {
    s.trim_matches(is_web_ws_or_invisible)
}

fn trimmed_web_range(text: &str, start: usize, end: usize) -> Range<usize> {
    let slice = &text[start..end];
    let lead = slice.len() - slice.trim_start_matches(is_web_ws_or_invisible).len();
    let t_start = start + lead;
    let t_end = start + slice.trim_end_matches(is_web_ws_or_invisible).len();
    if t_start >= t_end {
        t_start..t_start
    } else {
        t_start..t_end
    }
}

fn try_match_fenced_math(text: &str, line_start: usize) -> Option<FencedBlockMatch> {
    let first_nl_rel = text[line_start..].find('\n')?;
    let first_line_end = line_start + first_nl_rel;
    let first_line = &text[line_start..first_line_end];
    let lead_len = first_line.len() - first_line.trim_start_matches(is_web_ws_or_invisible).len();
    let fence_start = line_start + lead_len;
    let open_trimmed = trim_web_ws(&text[fence_start..first_line_end]);
    let after_ticks = open_trimmed.strip_prefix("```")?;
    if after_ticks.starts_with('`') {
        return None;
    }
    let lang = trim_web_ws(after_ticks);
    let body_start = first_line_end + 1;

    let mut scan = body_start;
    while scan <= text.len() {
        let next_nl = text[scan..].find('\n');
        let line_end = next_nl.map_or(text.len(), |rel| scan + rel);
        if trim_web_ws(&text[scan..line_end]) == "```" {
            let fence_end = line_end;
            let lower = lang.to_ascii_lowercase();
            if matches!(lower.as_str(), "latex" | "tex" | "math" | "mhchem" | "chem") {
                let inner_trimmed = trimmed_web_range(text, body_start, scan);
                if inner_trimmed.start >= inner_trimmed.end {
                    return Some(FencedBlockMatch::SkipPlain(fence_end));
                }
                let final_inner =
                    strip_outer_math_bracket_range(text, inner_trimmed.start, inner_trimmed.end)
                        .unwrap_or(inner_trimmed);
                return Some(FencedBlockMatch::Math {
                    fence_start,
                    fence_end,
                    inner_range: final_inner,
                });
            }
            if !lang.is_empty()
                && lang
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '+' | '#'))
            {
                return Some(FencedBlockMatch::SkipPlain(fence_end));
            }
            return None;
        }
        let Some(rel) = next_nl else {
            break;
        };
        scan += rel + 1;
    }
    None
}

fn strip_outer_escaped_brackets(s: &str) -> Option<(usize, usize)> {
    let (open_len, single_close, double_close, close_byte) = if s.starts_with(r"\\[") {
        (3usize, r"\]", r"\\]", b']')
    } else if s.starts_with(r"\[") {
        (2, r"\]", r"\\]", b']')
    } else if s.starts_with(r"\\(") {
        (3, r"\)", r"\\)", b')')
    } else if s.starts_with(r"\(") {
        (2, r"\)", r"\\)", b')')
    } else {
        return None;
    };
    let close_len = if s.ends_with(double_close) {
        3usize
    } else if s.ends_with(single_close) {
        2
    } else {
        return None;
    };
    if s.len() < open_len + close_len {
        return None;
    }
    let raw_inner = &s[open_len..s.len() - close_len];
    if crate::math::find_paired_close_delimiter(raw_inner.as_bytes(), 0, close_byte).is_some() {
        return None;
    }
    Some((open_len, close_len))
}

fn strip_outer_math_bracket_range(text: &str, start: usize, end: usize) -> Option<Range<usize>> {
    let s = &text[start..end];
    let (open_len, close_len) = if let Some((ol, cl)) = strip_outer_escaped_brackets(s) {
        (ol, cl)
    } else {
        let (ol, cl, marker) = if s.starts_with("$$") && s.ends_with("$$") && s.len() >= 4 {
            (2usize, 2usize, "$$")
        } else if !s.starts_with("$$") && s.starts_with('$') && s.ends_with('$') && s.len() >= 2 {
            (1, 1, "$")
        } else {
            return None;
        };
        let raw_inner = &s[ol..s.len() - cl];
        let bytes = raw_inner.as_bytes();
        if raw_inner
            .match_indices(marker)
            .any(|(idx, _)| !is_escaped_at(bytes, idx))
        {
            return None;
        }
        (ol, cl)
    };
    let abs_base = start + open_len;
    let abs_end = end - close_len;
    let range = trimmed_web_range(text, abs_base, abs_end);
    (range.start < range.end).then_some(range)
}

fn try_match_bare_mhchem(
    text: &str,
    bytes: &[u8],
    start: usize,
) -> Option<(MixedMathSegmentKind, usize, Range<usize>, bool)> {
    if bytes.get(start) != Some(&b'\\') {
        return None;
    }
    let cmd_offset = if bytes.get(start + 1) == Some(&b'\\') {
        2
    } else {
        1
    };
    let rest = &text[start + cmd_offset..];
    if !(rest.starts_with("ce") || rest.starts_with("pu")) {
        return None;
    }
    if bytes
        .get(start + cmd_offset + 2)
        .is_some_and(u8::is_ascii_alphabetic)
    {
        return None;
    }
    let mut j = start + cmd_offset + 2;
    while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
        j += 1;
    }
    if bytes.get(j) != Some(&b'{') {
        return None;
    }
    let brace_open = j;
    let mut depth = 0usize;
    while j < bytes.len() {
        if bytes[j] == b'\\' {
            j += 1;
            if j < bytes.len() {
                j += utf8_char_len(bytes, j);
            }
            continue;
        }
        if bytes[j] == b'{' {
            depth += 1;
        } else if bytes[j] == b'}' {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                let end = j + 1;
                if trim_web_ws(&text[brace_open + 1..j]).is_empty() {
                    return None;
                }
                return Some((MixedMathSegmentKind::InlineMath, end, start..end, true));
            }
        }
        j += utf8_char_len(bytes, j);
    }
    None
}

fn try_match_delimited_math(
    text: &str,
    bytes: &[u8],
    start: usize,
) -> Option<(MixedMathSegmentKind, usize, Range<usize>)> {
    let rest = &text[start..];
    if rest.starts_with(r"\\[") || rest.starts_with(r"\[") {
        let open_len = if rest.starts_with(r"\\[") { 3 } else { 2 };
        let (close, close_len) =
            crate::math::find_paired_close_delimiter(bytes, start + open_len, b']')?;
        let inner = start + open_len..close;
        return (!trim_web_ws(&text[inner.clone()]).is_empty()).then_some((
            MixedMathSegmentKind::DisplayMath,
            close + close_len,
            inner,
        ));
    }
    if rest.starts_with(r"\\(") || rest.starts_with(r"\(") {
        let open_len = if rest.starts_with(r"\\(") { 3 } else { 2 };
        let (close, close_len) =
            crate::math::find_paired_close_delimiter(bytes, start + open_len, b')')?;
        let inner = start + open_len..close;
        return (!trim_web_ws(&text[inner.clone()]).is_empty()).then_some((
            MixedMathSegmentKind::InlineMath,
            close + close_len,
            inner,
        ));
    }
    if rest.starts_with("$$") {
        let close = find_unescaped_marker(text, bytes, start + 2, "$$")?;
        let inner = start + 2..close;
        return (!trim_web_ws(&text[inner.clone()]).is_empty()).then_some((
            MixedMathSegmentKind::DisplayMath,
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
    if start > 0 && bytes[start - 1] == b'$' {
        return None;
    }
    if text[..start]
        .chars()
        .next_back()
        .is_some_and(|ch| ch.is_ascii_alphanumeric())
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
            if starts_with_currency_number(inner_slice) {
                return None;
            }
            if matches!(before_close, Some('(' | '[' | '{' | ':' | ';'))
                && after_close.is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '\\')
            {
                return None;
            }
            if !inner_slice.trim().is_empty() && looks_like_inline_math_body(inner_slice) {
                return Some((MixedMathSegmentKind::InlineMath, i + 1, start + 1..i));
            }
            return None;
        }
        i += utf8_char_len(bytes, i);
    }
    None
}

fn starts_with_currency_number(inner: &str) -> bool {
    let bytes = inner.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == 0 {
        return false;
    }
    if i + 1 < bytes.len() && matches!(bytes[i], b'.' | b',') && bytes[i + 1].is_ascii_digit() {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
    }
    bytes
        .get(i)
        .is_some_and(|&b| matches!(b, b')' | b']' | b';' | b':'))
}

fn looks_like_inline_math_body(inner: &str) -> bool {
    if inner.chars().any(|ch| {
        ch.is_alphabetic()
            || matches!(
                ch,
                '\\' | '^' | '_' | '=' | '+' | '-' | '*' | '/' | '<' | '>'
            )
    }) {
        return true;
    }
    let trimmed = inner.trim();
    trimmed.starts_with(['(', '[']) && trimmed.ends_with([')', ']']) && trimmed.contains([',', ';'])
}

#[derive(Clone)]
struct SpanStyle {
    font: TextFont,
    font_family: Option<String>,
    size: f32,
    color: Color,
    bold: bool,
    italic: bool,
    underline: bool,
    highlight: Option<Color>,
    is_link: bool,
    link_index: Option<usize>,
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
        is_chemistry: bool,
        color: Color,
        text_size: f32,
        underline: bool,
        highlight: Option<Color>,
        is_link: bool,
        link_index: Option<usize>,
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
    is_chemistry: bool,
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
        let link_index = self
            .links
            .iter()
            .position(|l| byte_pos >= l.byte_start && byte_pos < l.byte_end);
        let mut underline = link_index.is_some();
        let is_link = link_index.is_some();
        let mut highlight = None;
        let mut font = None;
        let mut font_family: Option<String> = None;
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
                if let Some(ref family) = sp.font_family {
                    font_family = Some(family.clone());
                    font = sp.font;
                } else if sp.font.is_some() {
                    font = sp.font;
                    font_family = None;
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
        let (eff_font, eff_family) =
            crate::fonts::resolve_run_font(self.item, font, font_family.as_deref());
        SpanStyle {
            font: eff_font,
            font_family: eff_family.map(str::to_string),
            size: size
                .unwrap_or(self.item.size)
                .clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE),
            color: eff_color,
            bold,
            italic,
            underline,
            highlight: highlight.filter(|c| c.a > 0.0),
            is_link,
            link_index,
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
        let style_pos = if seg.inner_range.start < seg.inner_range.end {
            seg.inner_range.start
        } else {
            seg.range.start
        };
        let style = resolver.style_at(style_pos);
        match seg.kind {
            MixedMathSegmentKind::PlainText => compiled.push(CompiledSegment {
                kind: MixedMathSegmentKind::PlainText,
                range: seg.range.clone(),
                is_chemistry: false,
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
                        is_chemistry: seg.is_chemistry,
                        svg: Some(svg),
                        style,
                    });
                } else {
                    compiled.push(CompiledSegment {
                        kind: MixedMathSegmentKind::PlainText,
                        range: seg.range.clone(),
                        is_chemistry: false,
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
                            is_chemistry: seg.is_chemistry,
                            color: seg.style.color,
                            text_size: seg.style.size,
                            underline: seg.style.underline,
                            highlight: seg.style.highlight,
                            is_link: seg.style.is_link,
                            link_index: seg.style.link_index,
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
                        self.push_display_math_line(svg, seg.style.clone(), seg.is_chemistry);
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
        let sys_font = crate::fonts::resolve_fontdue_font(
            style.font_family.as_deref(),
            style.bold,
            style.italic,
        );
        let rfont = sys_font
            .as_deref()
            .or_else(|| text_font_variant(style.bold, style.italic))
            .unwrap_or(self.base_font);
        let eff_family = if sys_font.is_some() {
            style.font_family.as_deref()
        } else {
            None
        };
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
                let full_w =
                    measure_str_width(self.item, rfont, style.font, eff_family, style.size, chunk);
                if full_w > avail_w && chunk.chars().count() > 1 {
                    for gch in chunk.chars() {
                        let s = gch.to_string();
                        let gw = measure_str_width(
                            self.item, rfont, style.font, eff_family, style.size, &s,
                        );
                        self.pending.push(InlineAtom::Text(InlineTextToken {
                            text: s,
                            width: gw,
                            is_ws: false,
                            style: style.clone(),
                        }));
                    }
                    continue;
                }
            }
            let w = measure_str_width(self.item, rfont, style.font, eff_family, style.size, chunk);
            self.pending.push(InlineAtom::Text(InlineTextToken {
                text: chunk.to_string(),
                width: w,
                is_ws,
                style: style.clone(),
            }));
        }
    }

    fn push_display_math_line(
        &mut self,
        svg: &Arc<RenderedMathSvg>,
        style: SpanStyle,
        is_chemistry: bool,
    ) {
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
                is_chemistry,
                color: style.color,
                text_size: style.size,
                underline: style.underline,
                highlight: style.highlight,
                is_link: style.is_link,
                link_index: style.link_index,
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
        let base_size = self.item.size.clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE);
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
                            font_family: tok.style.font_family,
                            size: tok.style.size,
                            color: tok.style.color,
                            bold: tok.style.bold,
                            italic: tok.style.italic,
                            underline: tok.style.underline,
                            highlight: tok.style.highlight,
                            is_link: tok.style.is_link,
                            link_index: tok.style.link_index,
                        }));
                    }
                    pen_x += tok.width;
                }
                InlineAtom::Math {
                    box_w,
                    box_h,
                    baseline_from_top,
                    is_chemistry,
                    color,
                    text_size,
                    underline,
                    highlight,
                    is_link,
                    link_index,
                    svg,
                } => {
                    items.push(MixedLineItem::Math(MixedMathBox {
                        x: pen_x,
                        y: baseline_y - baseline_from_top,
                        width: box_w,
                        height: box_h,
                        baseline_from_top,
                        display_mode: false,
                        is_chemistry,
                        color,
                        text_size,
                        underline,
                        highlight,
                        is_link,
                        link_index,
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
            (self.item.size.clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE)
                * self.item.line_spacing.clamp(0.8, 3.0))
            .max(1.0),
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
    (raw as f32).clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE)
}

fn can_merge_text_run(last: Option<&MixedLineItem>, tok: &InlineTextToken) -> bool {
    let Some(MixedLineItem::Text(prev)) = last else {
        return false;
    };
    prev.font == tok.style.font
        && prev.font_family == tok.style.font_family
        && (prev.size - tok.style.size).abs() <= 0.01
        && prev.color == tok.style.color
        && prev.bold == tok.style.bold
        && prev.italic == tok.style.italic
        && prev.underline == tok.style.underline
        && prev.highlight == tok.style.highlight
        && prev.is_link == tok.style.is_link
        && prev.link_index == tok.style.link_index
}

fn scale_math_box(
    svg: &RenderedMathSvg,
    text_size: f32,
    display_mode: bool,
    avail_w: f64,
) -> (f64, f64, f64) {
    let factor = if display_mode { 1.24 } else { 1.08 };
    let mut scale = (f64::from(text_size.clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE)) * factor / SVG_EM_PX)
        .clamp(0.05, 8.0);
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
    font_family: Option<&str>,
    size: f32,
    text: &str,
) -> f64 {
    let mut w = 0.0_f64;
    for ch in text.chars() {
        let repeats = if ch == '\t' { 4 } else { 1 };
        let gch = if ch == '\t' { ' ' } else { ch };
        let adv = char_advance_width(rfont, gch, item, font_kind, font_family, size);
        w += f64::from(repeats) * f64::from(adv);
    }
    w
}

fn append_modal_list_marker(
    svg: &mut String,
    kind: ListItemKind,
    pad: f64,
    line: &MixedLayoutLine,
    color: Color,
) {
    let [r, g, b, _] = color.to_rgba8();
    let col_hex = format!("#{r:02X}{g:02X}{b:02X}");
    let opacity = if color.a < 0.995 {
        format!(" fill-opacity=\"{:.3}\"", color.a)
    } else {
        String::new()
    };
    let line_top = pad + line.y_top;
    let gutter_w = line.indent_x;
    let base_sz = line.base_size;
    match kind {
        ListItemKind::Bullet => {
            let cx = pad + gutter_w * 0.45;
            let cy = line_top + f64::from(base_sz) * 0.55;
            let rad = f64::from((base_sz * 0.14).clamp(1.8, 6.0));
            let _ = writeln!(
                svg,
                "  <circle cx=\"{cx:.2}\" cy=\"{cy:.2}\" r=\"{rad:.2}\" fill=\"{col_hex}\"{opacity}/>"
            );
        }
        ListItemKind::Checkbox { checked } => {
            let bsz = f64::from((base_sz * 0.68).clamp(8.0, 44.0));
            let bx = pad + (gutter_w - bsz) * 0.4;
            let by = line_top + f64::from(base_sz) * 0.16;
            let sw = (bsz * 0.11).max(1.1);
            if checked {
                let chk = if papercraft_color::relative_luminance(color) > 0.45 {
                    "#141820"
                } else {
                    "#FFFFFF"
                };
                let _ = writeln!(
                    svg,
                    "  <rect x=\"{bx:.2}\" y=\"{by:.2}\" width=\"{bsz:.2}\" height=\"{bsz:.2}\" rx=\"2\" fill=\"{col_hex}\" stroke=\"{col_hex}\" stroke-width=\"{sw:.2}\"/>"
                );
                let _ = writeln!(
                    svg,
                    "  <polyline points=\"{:.2},{:.2} {:.2},{:.2} {:.2},{:.2}\" fill=\"none\" stroke=\"{chk}\" stroke-width=\"{:.2}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
                    bx + bsz * 0.22,
                    by + bsz * 0.54,
                    bx + bsz * 0.44,
                    by + bsz * 0.76,
                    bx + bsz * 0.80,
                    by + bsz * 0.28,
                    (bsz * 0.14).max(1.2)
                );
            } else {
                let _ = writeln!(
                    svg,
                    "  <rect x=\"{bx:.2}\" y=\"{by:.2}\" width=\"{bsz:.2}\" height=\"{bsz:.2}\" rx=\"2\" fill=\"none\" stroke=\"{col_hex}\" stroke-width=\"{sw:.2}\"/>"
                );
            }
        }
    }
}

fn append_modal_math_box(
    svg: &mut String,
    pad: f64,
    line_baseline_y: f64,
    mb: &MixedMathBox,
    scope_idx: &mut usize,
) {
    let bx = pad + mb.x;
    let by = pad + mb.y;
    let baseline = pad + line_baseline_y;
    if !mb.display_mode
        && let Some(hl) = mb.highlight
        && hl.a > 0.0
        && mb.width > 0.0
    {
        let [hr, hg, hb, _] = hl.to_rgba8();
        let _ = writeln!(
            svg,
            "  <rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" rx=\"2\" fill=\"#{hr:02X}{hg:02X}{hb:02X}\" fill-opacity=\"{:.3}\"/>",
            bx - 1.0,
            baseline - f64::from(mb.text_size) * 0.78,
            mb.width + 2.0,
            f64::from(mb.text_size) * 1.05,
            hl.a
        );
    }

    let mut ids = HashSet::new();
    if let Ok(raw_svg) = std::str::from_utf8(&mb.svg.svg_bytes) {
        collect_svg_ids(raw_svg, &mut ids);
    }
    let _ = append_embedded_svg_box(
        svg,
        &mb.svg.svg_bytes,
        [bx, by, mb.width, mb.height],
        0.0,
        &ids,
        *scope_idx,
    );
    *scope_idx += 1;

    if !mb.display_mode && (mb.underline || mb.is_link) && mb.width > 0.0 {
        let [r, g, b, _] = mb.color.to_rgba8();
        let opacity = if mb.color.a < 0.995 {
            format!(" stroke-opacity=\"{:.3}\"", mb.color.a)
        } else {
            String::new()
        };
        let uy = baseline + f64::from((mb.text_size * 0.14).max(1.5));
        let lw = f64::from((mb.text_size * 0.075).max(1.0));
        let _ = writeln!(
            svg,
            "  <line x1=\"{bx:.2}\" y1=\"{uy:.2}\" x2=\"{:.2}\" y2=\"{uy:.2}\" stroke=\"#{r:02X}{g:02X}{b:02X}\"{opacity} stroke-width=\"{lw:.2}\"/>",
            bx + mb.width
        );
    }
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
    let trimmed = validate_raw_latex_bounds(raw)?;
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
    let clean_color = color.sanitized();
    let synthetic = TextItem {
        text: trimmed.to_string(),
        size,
        color: clean_color,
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
        if let Some(kind) = line.list_kind {
            append_modal_list_marker(&mut svg, kind, pad, line, clean_color);
        }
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
                    append_modal_math_box(&mut svg, pad, line.baseline_y, mb, &mut scope_idx);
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

    #[test]
    fn scanner_handles_cjk_unicode_intervals_and_currency_math_on_same_line() {
        let cjk = "设$x=1$，则関数$f(x)=x^2$。";
        let cjk_math: Vec<&str> = scan_mixed_math_segments(cjk)
            .into_iter()
            .filter(|s| s.kind == MixedMathSegmentKind::InlineMath)
            .map(|s| &cjk[s.inner_range])
            .collect();
        assert_eq!(cjk_math, vec!["x=1", "f(x)=x^2"]);

        for ok in [
            "$α$",
            "$(0, 1)$",
            "$[0, 1]$",
            "$5x$",
            "$5 + x$",
            "$1, 2, \\dots$",
        ] {
            let segs = scan_mixed_math_segments(ok);
            assert!(
                segs.iter()
                    .any(|s| s.kind == MixedMathSegmentKind::InlineMath),
                "expected inline math for {ok:?}: {segs:?}"
            );
        }

        let price_and_math = "Price ($5) and ($x$)";
        let pm_math: Vec<&str> = scan_mixed_math_segments(price_and_math)
            .into_iter()
            .filter(|s| s.kind == MixedMathSegmentKind::InlineMath)
            .map(|s| &price_and_math[s.inner_range])
            .collect();
        assert_eq!(pm_math, vec!["x"]);

        let colon_and_math = "Cost:$5; formula:$x$";
        let cm_math: Vec<&str> = scan_mixed_math_segments(colon_and_math)
            .into_iter()
            .filter(|s| s.kind == MixedMathSegmentKind::InlineMath)
            .map(|s| &colon_and_math[s.inner_range])
            .collect();
        assert_eq!(cm_math, vec!["x"]);

        for literal in [
            "Prices are $5 and $10 today.",
            "Compare $5+$10 or R$50 e R$ 100.",
            "Costs $100$ or US$25 and 10$ to 20$.",
        ] {
            assert!(
                scan_mixed_math_segments(literal)
                    .iter()
                    .all(|s| s.kind == MixedMathSegmentKind::PlainText),
                "unexpected math segment in {literal:?}"
            );
        }
    }

    #[test]
    fn narrow_inline_math_preserves_sub_8pt_width_and_mhchem_compiles() {
        let mut doc = Document::new(794, 1123);
        doc.texts.push(Arc::new(TextItem {
            x: 40.0,
            y: 50.0,
            text: "Let $i$ be an index".to_string(),
            size: 12.0,
            ..TextItem::default()
        }));
        doc.sync_active_to_pages();

        let layout = layout_mixed_text_item(794, &doc.texts[0], |c| c).expect("mixed layout");
        let math_box = layout.lines[0]
            .items
            .iter()
            .find_map(|item| match item {
                MixedLineItem::Math(mb) => Some(mb),
                MixedLineItem::Text(_) => None,
            })
            .expect("inline $i$ box");
        assert!(
            math_box.width < 8.0,
            "expected narrow $i$ at 12pt to be < 8pt, got {}",
            math_box.width
        );

        let page_svg = render_document_svg(&doc);
        // Verify embedded math <svg ... width="..."> inside page_svg is not clamped to 8.
        let nested_pos = page_svg.rfind("<svg").expect("nested math svg present");
        let nested_tag_end = page_svg[nested_pos..].find('>').unwrap() + nested_pos;
        let nested_tag = &page_svg[nested_pos..nested_tag_end];
        assert!(
            !nested_tag.contains("width=\"8\""),
            "narrow inline math should not clamp to width=\"8\": {nested_tag}"
        );

        let modal_mixed = render_mixed_text_math_svg("Let $i$ be an index", Color::BLACK, false)
            .expect("modal mixed preview");
        let modal_str = std::str::from_utf8(&modal_mixed.svg_bytes).unwrap();
        let m_pos = modal_str.rfind("<svg").expect("nested modal math svg");
        let m_end = modal_str[m_pos..].find('>').unwrap() + m_pos;
        assert!(!modal_str[m_pos..m_end].contains("width=\"8\""));

        let chem = render_math_equation(r"\ce{H2O}", Color::BLACK, true).expect("mhchem compiles");
        assert!(chem.intrinsic_width > 4.0);
    }

    #[test]
    fn bare_and_delimited_mhchem_scan_and_render() {
        let chem_prose = r"Water is \ce{H2O} with \pu{75.3 J/mol}.";
        let segs = scan_mixed_math_segments(chem_prose);
        assert_eq!(segs.len(), 5);
        assert_eq!(segs[0].kind, MixedMathSegmentKind::PlainText);
        assert_eq!(&chem_prose[segs[0].range.clone()], "Water is ");
        assert_eq!(segs[1].kind, MixedMathSegmentKind::InlineMath);
        assert!(segs[1].is_chemistry);
        assert_eq!(&chem_prose[segs[1].inner_range.clone()], r"\ce{H2O}");
        assert_eq!(segs[2].kind, MixedMathSegmentKind::PlainText);
        assert_eq!(segs[3].kind, MixedMathSegmentKind::InlineMath);
        assert!(segs[3].is_chemistry);
        assert_eq!(&chem_prose[segs[3].inner_range.clone()], r"\pu{75.3 J/mol}");
        assert_eq!(segs[4].kind, MixedMathSegmentKind::PlainText);

        let chem_item = TextItem {
            text: chem_prose.to_string(),
            size: 16.0,
            max_width: Some(520.0),
            ..TextItem::default()
        };
        let chem_layout = layout_mixed_text_item(794, &chem_item, |c| c).expect("chem layout");
        assert_eq!(chem_layout.math_count, 2);
        let chem_boxes: Vec<&MixedMathBox> = chem_layout
            .lines
            .iter()
            .flat_map(|l| l.items.iter())
            .filter_map(|it| match it {
                MixedLineItem::Math(mb) => Some(mb),
                MixedLineItem::Text(_) => None,
            })
            .collect();
        assert_eq!(chem_boxes.len(), 2);
        assert!(chem_boxes.iter().all(|mb| mb.is_chemistry));
    }

    #[test]
    fn standalone_bare_latex_and_false_positive_guards() {
        for bare_formula in [
            r"\int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}",
            r"\frac{-b \pm \sqrt{b^2 - 4ac}}{2a}",
            r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}",
            r"\text{Area} = \pi r^2",
            r"K = \frac{[\ce{C}]}{[\ce{A}][\ce{B}]}",
            r"$$\ce{2H2 + O2 -> 2H2O}$$",
            r"$\ce{CO2 + H2O <=> H2CO3}$",
            "```latex\n\\frac{a}{b}\n```",
            "```math\n$$\\ce{H2O}$$\n```",
        ] {
            let item = TextItem {
                text: bare_formula.to_string(),
                size: 18.0,
                ..TextItem::default()
            };
            let layout = layout_mixed_text_item(794, &item, |c| c)
                .unwrap_or_else(|| panic!("expected valid formula layout for {bare_formula:?}"));
            assert_eq!(layout.math_count, 1, "formula: {bare_formula:?}");
        }

        // False-positive guards.
        for plain in [
            r"\center{x}",
            r"\put{x}",
            r"Integrate using the formula \int_0^1 x dx",
            "Prices are $5 and $10",
            r"C:\Users\alpha\notes.txt",
        ] {
            assert!(
                scan_mixed_math_segments(plain)
                    .iter()
                    .all(|s| s.kind == MixedMathSegmentKind::PlainText),
                "unexpected math segment for {plain:?}"
            );
        }

        let water_frac = r"Water is \frac{1}{2}";
        let wf_segs = scan_mixed_math_segments(water_frac);
        assert!(
            wf_segs
                .iter()
                .all(|s| s.kind == MixedMathSegmentKind::PlainText),
            "bare prose + fraction must stay plain text: {wf_segs:?}"
        );

        assert!(crate::math::is_valid_math_segment(r"\frac{a}{b}", false));
        assert!(crate::math::is_valid_math_segment(r"\ce{H2O}", false));
        assert!(crate::math::is_valid_math_segment(
            r"\pu{123 kJ/mol}",
            false
        ));
        assert!(!crate::math::is_valid_math_segment("", false));
        assert!(!crate::math::is_valid_math_segment(r"\frac{1", false));
        assert!(!crate::math::is_valid_math_segment(r"\ce{", false));
    }

    #[test]
    fn mixed_text_latex_mhchem_and_user_highlights_export_cleanly() {
        let text = r"Note $x^2$ and \ce{H2O} at \pu{123 kJ/mol}".to_string();
        let mut item = TextItem {
            x: 64.0,
            y: 72.0,
            text: text.clone(),
            size: 16.0,
            max_width: Some(520.0),
            ..TextItem::default()
        };
        let hl_yellow = Color::from_rgba8(0xFE, 0xF0, 0x8A, 0xCC);
        item.set_span_highlight(0, text.len(), Some(hl_yellow));

        let mut doc = Document::new(794, 1123);
        doc.texts.push(Arc::new(item));
        doc.sync_active_to_pages();

        let layout = layout_mixed_text_item(794, &doc.texts[0], |c| c).expect("mixed layout");
        assert_eq!(layout.math_count, 3);
        let chem_flags: Vec<bool> = layout
            .lines
            .iter()
            .flat_map(|l| l.items.iter())
            .filter_map(|it| match it {
                MixedLineItem::Math(mb) => Some(mb.is_chemistry),
                MixedLineItem::Text(_) => None,
            })
            .collect();
        assert_eq!(chem_flags, vec![false, true, true]);

        let pdf = export_notebook_pdf(&doc);
        let pdf_text = String::from_utf8_lossy(&pdf);
        assert!(pdf.starts_with(b"%PDF-1.4"));
        assert!(!pdf_text.contains("/Subtype /Image"));

        let svg = render_document_svg(&doc);
        assert!(svg.matches("<svg").count() >= 4);
        let png = render_document(&doc, None).encode_png().expect("png");
        assert!(!png.is_empty());
    }

    #[test]
    fn assistant_response_preprocessing_and_isolated_error_fallback() {
        let response = concat!(
            "Here is the quadratic formula with web spaces:\u{00A0}",
            r"\\( \\frac{a}{b} \\)",
            " and $x^2\u{00A0}+\u{200B}\u{00A0}1$.\n\n",
            "```latex\n",
            r"\\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}",
            "\n```\n\n",
            "Chemistry:\n",
            "```math\n$$\n\n\\ce{2H2 + O2 -> 2H2O}\n\n$$\n```\n\n",
            "Broken delimiters across lines:\n",
            "\\[\n\n\\int_0^1\nx^2\\,dx\n\n\\]\n\n",
            "```python\nprice = \"$5 and $10\"\n```\n\n",
            "Malformed sibling ",
            r"$\unknowncmd{x}$",
            " and ",
            r"$\frac{1}{2$",
            " plus unclosed ",
            r"$$\frac{1",
            " next to valid $E = mc^2$."
        );

        let item = TextItem {
            x: 48.0,
            y: 64.0,
            text: response.to_string(),
            size: 16.0,
            max_width: Some(560.0),
            ..TextItem::default()
        };
        let layout = layout_mixed_text_item(794, &item, |c| c).expect("layout succeeds");
        assert_eq!(layout.math_count, 6);

        let mut plain_text_joined = String::new();
        for line in &layout.lines {
            for entry in &line.items {
                if let MixedLineItem::Text(run) = entry {
                    plain_text_joined.push_str(&run.text);
                }
            }
        }
        assert!(plain_text_joined.contains(r"\unknowncmd{x}"));
        assert!(plain_text_joined.contains(r"\frac{1}{2$"));
        assert!(plain_text_joined.contains(r"$$\frac{1"));
        assert!(plain_text_joined.contains("price = \"$5 and $10\""));

        let mut doc = Document::new(794, 1123);
        doc.texts.push(Arc::new(item));
        doc.sync_active_to_pages();
        assert!(export_notebook_pdf(&doc).starts_with(b"%PDF-1.4"));
        assert!(render_document_svg(&doc).matches("<svg").count() >= 7);
        assert!(!render_document(&doc, None).encode_png().unwrap().is_empty());
    }

    #[test]
    fn double_and_mixed_escaped_inline_and_block_delimiters_render_consistently() {
        let text = concat!(
            r"Inline \\(E = mc^2\\), frac \\(\frac{a}{b}\\), ",
            r"mixed \\(x + 1\) and \(y + 2\\), ",
            r"nested parens \\(f(x) = (x+1)^2\\), ",
            r"wrapped (see \\(x > 0\\)), ",
            r"block \\[a^2 + b^2 = c^2\\], ",
            r"normal (prose) and unpaired path\\(test)."
        );
        let segs = scan_mixed_math_segments(text);
        let math_segs: Vec<&MixedMathSegment> = segs
            .iter()
            .filter(|s| s.kind != MixedMathSegmentKind::PlainText)
            .collect();
        assert_eq!(math_segs.len(), 7, "segments: {segs:?}");
        assert_eq!(math_segs[0].kind, MixedMathSegmentKind::InlineMath);
        assert_eq!(&text[math_segs[0].inner_range.clone()], "E = mc^2");
        assert_eq!(math_segs[1].kind, MixedMathSegmentKind::InlineMath);
        assert_eq!(&text[math_segs[1].inner_range.clone()], r"\frac{a}{b}");
        assert_eq!(math_segs[2].kind, MixedMathSegmentKind::InlineMath);
        assert_eq!(&text[math_segs[2].inner_range.clone()], "x + 1");
        assert_eq!(math_segs[3].kind, MixedMathSegmentKind::InlineMath);
        assert_eq!(&text[math_segs[3].inner_range.clone()], "y + 2");
        assert_eq!(math_segs[4].kind, MixedMathSegmentKind::InlineMath);
        assert_eq!(&text[math_segs[4].inner_range.clone()], "f(x) = (x+1)^2");
        assert_eq!(math_segs[5].kind, MixedMathSegmentKind::InlineMath);
        assert_eq!(&text[math_segs[5].inner_range.clone()], "x > 0");
        assert_eq!(math_segs[6].kind, MixedMathSegmentKind::DisplayMath);
        assert_eq!(&text[math_segs[6].inner_range.clone()], "a^2 + b^2 = c^2");

        let item = TextItem {
            text: text.to_string(),
            size: 16.0,
            max_width: Some(600.0),
            ..TextItem::default()
        };
        let layout = layout_mixed_text_item(794, &item, |c| c).expect("layout succeeds");
        assert_eq!(layout.math_count, 7);

        let plain_joined: String = layout
            .lines
            .iter()
            .flat_map(|l| l.items.iter())
            .filter_map(|it| match it {
                MixedLineItem::Text(r) => Some(r.text.as_str()),
                MixedLineItem::Math(_) => None,
            })
            .collect();
        assert!(plain_joined.contains("normal (prose)"));
        assert!(plain_joined.contains(r"path\\(test)"));
    }
}
