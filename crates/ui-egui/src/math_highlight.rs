//! Live LaTeX and `mhchem` syntax highlighting for the inline canvas text editor.

use std::ops::Range;

use egui::Color32;
use papercraft_engine::{MixedMathSegmentKind, is_valid_math_segment, scan_mixed_math_segments};

/// Semantic kind of syntax-highlighted formula segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FormulaFlavor {
    Latex,
    Chemistry,
}

/// Token category assigned inside detected LaTeX / `mhchem` spans.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LatexHighlightKind {
    MathBody,
    Delimiter,
    Command,
    Brace,
    Operator,
}

/// Theme-aware palette used when syntax highlighting valid LaTeX and `mhchem` formulas.
///
/// Uses cool indigo (LaTeX) and emerald/teal (chemistry) pills that stay visually distinct from
/// warm user text highlights such as `#FEF08ACC`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LatexHighlightPalette {
    pub(crate) pill_bg: Color32,
    pub(crate) chem_pill_bg: Color32,
    pub(crate) delimiter: Color32,
    pub(crate) chem_delimiter: Color32,
    pub(crate) command: Color32,
    pub(crate) chem_command: Color32,
    pub(crate) brace: Color32,
    pub(crate) operator: Color32,
    pub(crate) math_body_override: Option<Color32>,
}

/// Builds a subtle, theme-independent syntax highlighting palette for light or dark paper.
#[must_use]
pub(crate) fn palette_for_background(is_dark_bg: bool) -> LatexHighlightPalette {
    if is_dark_bg {
        LatexHighlightPalette {
            pill_bg: Color32::from_rgba_unmultiplied(0x81, 0x8C, 0xF8, 42),
            chem_pill_bg: Color32::from_rgba_unmultiplied(0x2D, 0xD4, 0xBF, 40),
            delimiter: Color32::from_rgb(0x93, 0xC5, 0xFD),
            chem_delimiter: Color32::from_rgb(0x34, 0xD3, 0x99),
            command: Color32::from_rgb(0xC4, 0xB5, 0xFD),
            chem_command: Color32::from_rgb(0x34, 0xD3, 0x99),
            brace: Color32::from_rgb(0x5E, 0xEA, 0xD4),
            operator: Color32::from_rgb(0xFC, 0xD3, 0x4D),
            math_body_override: None,
        }
    } else {
        LatexHighlightPalette {
            pill_bg: Color32::from_rgba_unmultiplied(0x4F, 0x46, 0xE5, 24),
            chem_pill_bg: Color32::from_rgba_unmultiplied(0x0D, 0x94, 0x88, 24),
            delimiter: Color32::from_rgb(0x43, 0x38, 0xCA),
            chem_delimiter: Color32::from_rgb(0x0F, 0x76, 0x6E),
            command: Color32::from_rgb(0x6D, 0x28, 0xD9),
            chem_command: Color32::from_rgb(0x04, 0x78, 0x57),
            brace: Color32::from_rgb(0x0F, 0x76, 0x6E),
            operator: Color32::from_rgb(0xB4, 0x53, 0x09),
            math_body_override: None,
        }
    }
}

/// Chooses a high-contrast syntax palette for formulas sitting inside a user text highlight.
#[must_use]
pub(crate) fn palette_for_user_highlight(hl: papercraft_color::Color) -> LatexHighlightPalette {
    let clean = hl.sanitized();
    if papercraft_color::relative_luminance(clean) > 0.45 {
        let mut pal = palette_for_background(false);
        pal.math_body_override = Some(Color32::from_rgb(0x0F, 0x17, 0x2A));
        pal
    } else {
        let mut pal = palette_for_background(true);
        pal.math_body_override = Some(Color32::from_rgb(0xF8, 0xFA, 0xFC));
        pal
    }
}

/// Collects sorted, non-overlapping UTF-8 byte ranges for every valid LaTeX or `mhchem` formula
/// inside `text`, tagging delimiters, `\commands`, braces, operators, reaction arrows, and body.
#[must_use]
pub(crate) fn collect_mixed_math_highlight_spans(
    text: &str,
) -> Vec<(Range<usize>, LatexHighlightKind, FormulaFlavor)> {
    let mut out = Vec::new();
    for seg in scan_mixed_math_segments(text) {
        if seg.kind == MixedMathSegmentKind::PlainText {
            continue;
        }
        let display_mode = seg.kind == MixedMathSegmentKind::DisplayMath;
        if !is_valid_math_segment(&text[seg.inner_range.clone()], display_mode) {
            continue;
        }
        let flavor = if seg.is_chemistry {
            FormulaFlavor::Chemistry
        } else {
            FormulaFlavor::Latex
        };
        if seg.range.start < seg.inner_range.start {
            out.push((
                seg.range.start..seg.inner_range.start,
                LatexHighlightKind::Delimiter,
                flavor,
            ));
        }
        push_inner_latex_tokens(text, seg.inner_range.clone(), flavor, &mut out);
        if seg.inner_range.end < seg.range.end {
            out.push((
                seg.inner_range.end..seg.range.end,
                LatexHighlightKind::Delimiter,
                flavor,
            ));
        }
    }
    out
}

fn push_inner_latex_tokens(
    text: &str,
    range: Range<usize>,
    flavor: FormulaFlavor,
    out: &mut Vec<(Range<usize>, LatexHighlightKind, FormulaFlavor)>,
) {
    let bytes = text.as_bytes();
    let mut i = range.start.min(text.len());
    let limit = range.end.min(text.len());
    let mut body_start = i;

    while i < limit {
        let b = bytes[i];
        if b == b'\\' {
            if body_start < i {
                out.push((body_start..i, LatexHighlightKind::MathBody, flavor));
            }
            let cmd_start = i;
            i += 1;
            if i < limit && bytes[i] == b'\\' && i + 1 < limit && bytes[i + 1].is_ascii_alphabetic()
            {
                i += 1;
            }
            if i < limit && bytes[i].is_ascii_alphabetic() {
                while i < limit && bytes[i].is_ascii_alphabetic() {
                    i += 1;
                }
            } else if i < limit {
                i += text[i..limit].chars().next().map_or(1, char::len_utf8);
            }
            out.push((cmd_start..i, LatexHighlightKind::Command, flavor));
            body_start = i;
            continue;
        }
        if flavor == FormulaFlavor::Chemistry {
            let rest = &text[i..limit];
            let arrow_len = if rest.starts_with("<=>") || rest.starts_with("<->") {
                3
            } else if rest.starts_with("->") || rest.starts_with("<-") {
                2
            } else {
                0
            };
            if arrow_len > 0 {
                if body_start < i {
                    out.push((body_start..i, LatexHighlightKind::MathBody, flavor));
                }
                out.push((i..i + arrow_len, LatexHighlightKind::Operator, flavor));
                i += arrow_len;
                body_start = i;
                continue;
            }
        }
        let kind = match b {
            b'{' | b'}' | b'[' | b']' => Some(LatexHighlightKind::Brace),
            b'^' | b'_' | b'&' => Some(LatexHighlightKind::Operator),
            _ => None,
        };
        if let Some(tok_kind) = kind {
            if body_start < i {
                out.push((body_start..i, LatexHighlightKind::MathBody, flavor));
            }
            out.push((i..i + 1, tok_kind, flavor));
            i += 1;
            body_start = i;
            continue;
        }
        i += text[i..limit].chars().next().map_or(1, char::len_utf8);
    }
    if body_start < limit {
        out.push((body_start..limit, LatexHighlightKind::MathBody, flavor));
    }
}

pub(crate) fn token_foreground(
    kind: LatexHighlightKind,
    flavor: FormulaFlavor,
    pal: &LatexHighlightPalette,
    fallback: Color32,
) -> Color32 {
    match (kind, flavor) {
        (LatexHighlightKind::MathBody, _) => pal.math_body_override.unwrap_or(fallback),
        (LatexHighlightKind::Delimiter, FormulaFlavor::Latex) => pal.delimiter,
        (LatexHighlightKind::Delimiter, FormulaFlavor::Chemistry) => pal.chem_delimiter,
        (LatexHighlightKind::Command, FormulaFlavor::Latex) => pal.command,
        (LatexHighlightKind::Command, FormulaFlavor::Chemistry) => pal.chem_command,
        (LatexHighlightKind::Brace, _) => pal.brace,
        (LatexHighlightKind::Operator, _) => pal.operator,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn latex_and_chemistry_have_distinct_syntax_highlights_and_invalid_stays_plain() {
        let text = r"Mix $\frac{a}{b}$ and \ce{2H2 + O2 -> 2H2O} plus broken $\frac{1$";
        let spans = collect_mixed_math_highlight_spans(text);
        assert!(
            spans
                .iter()
                .any(|(r, k, f)| *k == LatexHighlightKind::Command
                    && *f == FormulaFlavor::Latex
                    && &text[r.clone()] == r"\frac"),
            "expected LaTeX command span in {spans:?}"
        );
        assert!(
            spans
                .iter()
                .any(|(r, k, f)| *k == LatexHighlightKind::Command
                    && *f == FormulaFlavor::Chemistry
                    && &text[r.clone()] == r"\ce"),
            "expected mhchem command span in {spans:?}"
        );
        assert!(
            spans
                .iter()
                .any(|(r, k, f)| *k == LatexHighlightKind::Operator
                    && *f == FormulaFlavor::Chemistry
                    && &text[r.clone()] == "->"),
            "expected mhchem reaction arrow operator span in {spans:?}"
        );
        let broken_start = text.find(r"$\frac{1$").unwrap();
        assert!(
            spans.iter().all(|(r, _, _)| r.end <= broken_start),
            "invalid formula must not receive syntax highlight spans: {spans:?}"
        );

        let light = palette_for_background(false);
        assert_ne!(light.pill_bg, light.chem_pill_bg);
        assert_ne!(light.delimiter, light.chem_delimiter);
        assert_ne!(light.command, light.chem_command);
    }

    #[test]
    fn embedded_fences_and_double_escaped_formulas_highlight_while_invalid_stays_plain() {
        let text = concat!(
            "Intro prose\n```latex\n",
            r"\\frac{a}{b}",
            "\n```\nAnd broken ",
            r"$\unknowncommand{x}$",
            " stays unhighlighted."
        );
        let spans = collect_mixed_math_highlight_spans(text);
        assert!(
            spans
                .iter()
                .any(|(r, k, f)| *k == LatexHighlightKind::Command
                    && *f == FormulaFlavor::Latex
                    && &text[r.clone()] == r"\\frac"),
            "expected double-escaped command span in {spans:?}"
        );
        let broken_start = text.find(r"$\unknowncommand{x}$").unwrap();
        assert!(
            spans.iter().all(|(r, _, _)| r.end <= broken_start),
            "invalid formula must stay unhighlighted without error tokens: {spans:?}"
        );

        let inline_escaped =
            r"Inline \\(x^2\\) and mixed \\(\frac{a}{b}\) plus (normal) and unpaired \\(bad).";
        let inline_spans = collect_mixed_math_highlight_spans(inline_escaped);
        assert!(
            inline_spans
                .iter()
                .any(|(r, k, f)| *k == LatexHighlightKind::Delimiter
                    && *f == FormulaFlavor::Latex
                    && &inline_escaped[r.clone()] == r"\\("),
            "expected double-escaped inline delimiter highlight in {inline_spans:?}"
        );
        assert!(
            inline_spans
                .iter()
                .any(|(r, k, f)| *k == LatexHighlightKind::Command
                    && *f == FormulaFlavor::Latex
                    && &inline_escaped[r.clone()] == r"\frac"),
            "expected mixed inline command highlight in {inline_spans:?}"
        );
        let normal_pos = inline_escaped.find("(normal)").unwrap();
        assert!(
            inline_spans.iter().all(|(r, _, _)| r.end <= normal_pos),
            "normal parens and unpaired \\\\( must stay plain: {inline_spans:?}"
        );
    }

    #[test]
    fn user_text_highlight_palette_stays_readable_and_separated() {
        let hl_yellow = papercraft_color::Color::from_rgba8(0xFE, 0xF0, 0x8A, 0xCC);
        let pal = palette_for_user_highlight(hl_yellow);
        assert_eq!(
            pal.math_body_override,
            Some(Color32::from_rgb(0x0F, 0x17, 0x2A))
        );
        assert_eq!(
            token_foreground(
                LatexHighlightKind::MathBody,
                FormulaFlavor::Latex,
                &pal,
                Color32::WHITE
            ),
            Color32::from_rgb(0x0F, 0x17, 0x2A)
        );
    }
}
