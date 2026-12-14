//! Live LaTeX syntax highlighting shared between the inline canvas text editor
//! and the Equation Editor modal.

use std::ops::Range;

use egui::Color32;
use papercraft_engine::{MixedMathSegmentKind, scan_mixed_math_segments};

use crate::theme::Tokens;

/// Token category assigned inside detected LaTeX math spans.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LatexHighlightKind {
    MathBody,
    Delimiter,
    Command,
    Brace,
    Operator,
}

/// Theme-aware palette used when syntax highlighting LaTeX source code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LatexHighlightPalette {
    pub(crate) pill_bg: Color32,
    pub(crate) delimiter: Color32,
    pub(crate) command: Color32,
    pub(crate) brace: Color32,
    pub(crate) operator: Color32,
}

/// Builds a subtle, accessible syntax highlighting palette for either dark or light surfaces.
#[must_use]
pub(crate) fn palette_for_background(is_dark_bg: bool, accent: Color32) -> LatexHighlightPalette {
    if is_dark_bg {
        LatexHighlightPalette {
            pill_bg: accent.gamma_multiply(0.22),
            delimiter: accent,
            command: Color32::from_rgb(0xC4, 0xB5, 0xFD),
            brace: Color32::from_rgb(0x5E, 0xEA, 0xD4),
            operator: Color32::from_rgb(0xFC, 0xD3, 0x4D),
        }
    } else {
        LatexHighlightPalette {
            pill_bg: accent.gamma_multiply(0.11),
            delimiter: accent,
            command: Color32::from_rgb(0x6D, 0x28, 0xD9),
            brace: Color32::from_rgb(0x0F, 0x76, 0x6E),
            operator: Color32::from_rgb(0xB4, 0x53, 0x09),
        }
    }
}

/// Collects sorted, non-overlapping UTF-8 byte ranges for every detected delimited formula
/// inside `text`, tagging delimiters, `\commands`, braces, operators, and math body tokens.
#[must_use]
pub(crate) fn collect_mixed_math_highlight_spans(
    text: &str,
) -> Vec<(Range<usize>, LatexHighlightKind)> {
    let mut out = Vec::new();
    for seg in scan_mixed_math_segments(text) {
        if seg.kind == MixedMathSegmentKind::PlainText {
            continue;
        }
        if seg.range.start < seg.inner_range.start {
            out.push((
                seg.range.start..seg.inner_range.start,
                LatexHighlightKind::Delimiter,
            ));
        }
        push_inner_latex_tokens(text, seg.inner_range.clone(), &mut out);
        if seg.inner_range.end < seg.range.end {
            out.push((
                seg.inner_range.end..seg.range.end,
                LatexHighlightKind::Delimiter,
            ));
        }
    }
    out
}

fn push_inner_latex_tokens(
    text: &str,
    range: Range<usize>,
    out: &mut Vec<(Range<usize>, LatexHighlightKind)>,
) {
    let bytes = text.as_bytes();
    let mut i = range.start.min(text.len());
    let limit = range.end.min(text.len());
    let mut body_start = i;

    while i < limit {
        let b = bytes[i];
        if b == b'\\' {
            if body_start < i {
                out.push((body_start..i, LatexHighlightKind::MathBody));
            }
            let cmd_start = i;
            i += 1;
            if i < limit && bytes[i].is_ascii_alphabetic() {
                while i < limit && bytes[i].is_ascii_alphabetic() {
                    i += 1;
                }
            } else if i < limit {
                i += text[i..limit].chars().next().map_or(1, char::len_utf8);
            }
            out.push((cmd_start..i, LatexHighlightKind::Command));
            body_start = i;
            continue;
        }
        let kind = match b {
            b'{' | b'}' | b'[' | b']' => Some(LatexHighlightKind::Brace),
            b'^' | b'_' | b'&' => Some(LatexHighlightKind::Operator),
            _ => None,
        };
        if let Some(tok_kind) = kind {
            if body_start < i {
                out.push((body_start..i, LatexHighlightKind::MathBody));
            }
            out.push((i..i + 1, tok_kind));
            i += 1;
            body_start = i;
            continue;
        }
        i += text[i..limit].chars().next().map_or(1, char::len_utf8);
    }
    if body_start < limit {
        out.push((body_start..limit, LatexHighlightKind::MathBody));
    }
}

/// Builds a syntax-highlighted `LayoutJob` for the Equation Editor modal input field while
/// preserving `job.text == text` for exact caret and IME mapping.
#[must_use]
pub(crate) fn build_math_modal_layout_job(
    text: &str,
    wrap_width: f32,
    font_id: egui::FontId,
    t: &Tokens,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let pal = palette_for_background(t.is_dark, t.accent);
    let base_fmt = egui::TextFormat {
        font_id: font_id.clone(),
        color: t.text,
        ..Default::default()
    };

    if text.is_empty() {
        job.append("", 0.0, base_fmt);
    } else {
        let mixed_spans = collect_mixed_math_highlight_spans(text);
        if mixed_spans.is_empty() {
            let mut raw_tokens = Vec::new();
            push_inner_latex_tokens(text, 0..text.len(), &mut raw_tokens);
            for (range, kind) in raw_tokens {
                let mut fmt = base_fmt.clone();
                fmt.color = token_foreground(kind, &pal, t.text);
                job.append(&text[range], 0.0, fmt);
            }
        } else {
            let mut cursor = 0usize;
            for (range, kind) in mixed_spans {
                if range.start > cursor {
                    job.append(&text[cursor..range.start], 0.0, base_fmt.clone());
                }
                let mut fmt = base_fmt.clone();
                fmt.background = pal.pill_bg;
                fmt.color = token_foreground(kind, &pal, t.text);
                job.append(&text[range.clone()], 0.0, fmt);
                cursor = range.end;
            }
            if cursor < text.len() {
                job.append(&text[cursor..], 0.0, base_fmt);
            }
        }
    }

    job.wrap = egui::text::TextWrapping {
        max_width: wrap_width.max(24.0),
        ..Default::default()
    };
    job
}

pub(crate) fn token_foreground(
    kind: LatexHighlightKind,
    pal: &LatexHighlightPalette,
    fallback: Color32,
) -> Color32 {
    match kind {
        LatexHighlightKind::MathBody => fallback,
        LatexHighlightKind::Delimiter => pal.delimiter,
        LatexHighlightKind::Command => pal.command,
        LatexHighlightKind::Brace => pal.brace,
        LatexHighlightKind::Operator => pal.operator,
    }
}
