//! Decoupled LaTeX math rendering boundary for PaperCraft.
//!
//! All external math-typesetting crate dependencies (`ratex-*`) stay isolated inside this module
//! behind [`MathRenderBackend`] so the rendering engine can be swapped without touching the
//! document schema, storage format, engine commands, or UI layers.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fmt;
use std::sync::Arc;

use papercraft_color::Color;
use papercraft_doc::{MAX_IMAGE_SVG_BYTES, MAX_MATH_LATEX_CHARS};
use ratex_layout::{LayoutOptions, layout, to_display_list, validate_layout};
use ratex_parser::parse;
use ratex_svg::{SvgColorSyntax, SvgOptions, render_to_svg_with_color_syntax};
use ratex_types::{Color as RatexColor, MathStyle};

use crate::svg::normalize_and_validate_svg;

/// Default layout font size in page points used when compiling equations to SVG.
pub const DEFAULT_MATH_FONT_SIZE_PT: f64 = 32.0;
/// Default outer padding in page points around compiled equation SVGs.
pub const DEFAULT_MATH_PADDING_PT: f64 = 4.0;
/// Compact outer padding in page points used for inline formulas embedded in normal text.
pub const INLINE_MATH_PADDING_PT: f64 = 1.5;

const MAX_MATH_LATEX_BYTES: usize = 16 * 1024;
const MAX_MATH_NESTING_DEPTH: usize = 32;
const MAX_MATH_COMMANDS: usize = 512;
const MAX_PMB_COMMANDS: usize = 8;
const MATH_SVG_CACHE_CAPACITY: usize = 256;

/// Normalized LaTeX formula detected from pasted clipboard text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetectedLatexFormula {
    pub latex: String,
    pub display_mode: bool,
}

/// Input specification for rendering a standalone LaTeX math equation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MathRenderRequest<'a> {
    pub latex: &'a str,
    pub color: Color,
    pub display_mode: bool,
}

/// Self-contained vector SVG output produced by a [`MathRenderBackend`].
#[derive(Clone, Debug, PartialEq)]
pub struct RenderedMathSvg {
    pub svg_bytes: Vec<u8>,
    pub intrinsic_width: f64,
    pub intrinsic_height: f64,
    pub baseline_from_top: f64,
}

/// Errors produced while validating or rendering a LaTeX math equation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MathRenderError {
    EmptyInput,
    InputTooLong,
    NestingTooDeep,
    TooManyCommands,
    UnsupportedConstruct(String),
    ParseFailed(String),
    RenderFailed(String),
}

impl fmt::Display for MathRenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyInput => write!(f, "Enter a LaTeX math formula first."),
            Self::InputTooLong => write!(
                f,
                "Equation is too long (maximum {MAX_MATH_LATEX_CHARS} characters)."
            ),
            Self::NestingTooDeep => write!(
                f,
                "Equation nesting is too deep (maximum {MAX_MATH_NESTING_DEPTH} levels)."
            ),
            Self::TooManyCommands => write!(
                f,
                "Equation uses too many LaTeX commands (maximum {MAX_MATH_COMMANDS})."
            ),
            Self::UnsupportedConstruct(msg) | Self::ParseFailed(msg) | Self::RenderFailed(msg) => {
                write!(f, "{msg}")
            }
        }
    }
}

impl std::error::Error for MathRenderError {}

/// Engine-agnostic contract for turning a LaTeX math formula into self-contained vector SVG.
pub trait MathRenderBackend {
    fn render_svg(&self, req: &MathRenderRequest<'_>) -> Result<RenderedMathSvg, MathRenderError>;
}

/// Current pure-Rust RaTeX typesetting backend.
#[derive(Clone, Copy, Debug, Default)]
pub struct RatexBackend;

/// Normalizes web-pasted whitespace, double-escaped LaTeX backslashes, and irregular line breaks
/// inside a single formula body before parsing.
#[must_use]
pub fn preprocess_latex_formula(raw: &str, display_mode: bool) -> String {
    let normalized = normalize_web_whitespace(raw);
    let collapsed = collapse_double_escaped_backslashes(&normalized);
    clean_irregular_formula_line_breaks(&collapsed, display_mode)
}

pub(crate) fn is_escaped_byte_at(bytes: &[u8], idx: usize) -> bool {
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

/// Finds the earliest escaped closing parenthesis/bracket (`\)`, `\]`, `\\)`, or `\\]`)
/// starting at `from`, returning `(close_start, close_len)`.
pub(crate) fn find_paired_close_delimiter(
    bytes: &[u8],
    from: usize,
    close_byte: u8,
) -> Option<(usize, usize)> {
    let mut i = from;
    while i < bytes.len() {
        if bytes[i] == close_byte {
            let mut cur = i;
            while cur > from && bytes[cur - 1] == b'\\' {
                cur -= 1;
            }
            let bs = i - cur;
            if bs == 1 || bs == 3 {
                return Some((i - 1, 2));
            }
            if bs == 2 {
                return Some((i - 2, 3));
            }
        }
        i += 1;
    }
    None
}

fn try_skip_non_math_code_fence(raw: &str, line_start: usize) -> Option<usize> {
    let first_nl_rel = raw[line_start..].find('\n')?;
    let first_line_end = line_start + first_nl_rel;
    let trimmed = raw[line_start..first_line_end].trim();
    let after_ticks = trimmed.strip_prefix("```")?;
    if after_ticks.starts_with('`') {
        return None;
    }
    let lang = after_ticks.trim();
    if lang.is_empty()
        || matches!(
            lang.to_ascii_lowercase().as_str(),
            "latex" | "tex" | "math" | "mhchem" | "chem"
        )
        || !lang
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '+' | '#'))
    {
        return None;
    }
    let mut scan = first_line_end + 1;
    while scan <= raw.len() {
        let next_nl = raw[scan..].find('\n');
        let line_end = next_nl.map_or(raw.len(), |rel| scan + rel);
        if raw[scan..line_end].trim() == "```" {
            return Some(line_end);
        }
        let rel = next_nl?;
        scan += rel + 1;
    }
    None
}

fn find_closed_double_dollar_end(raw: &str, bytes: &[u8], start: usize) -> Option<usize> {
    if !raw[start..].starts_with("$$") {
        return None;
    }
    let mut search = start + 2;
    while search <= raw.len() {
        let rel = raw[search..].find("$$")?;
        let pos = search + rel;
        if !is_escaped_byte_at(bytes, pos) {
            return Some(pos + 2);
        }
        search = pos + 1;
    }
    None
}

fn try_copy_paired_delimiter(
    raw: &str,
    bytes: &[u8],
    start: usize,
    out: &mut String,
) -> Option<usize> {
    let rest = &raw[start..];
    let (open_len, close_byte, norm_open, norm_close) = if rest.starts_with(r"\\(") {
        (3usize, b')', r"\(", r"\)")
    } else if rest.starts_with(r"\(") {
        (2, b')', r"\(", r"\)")
    } else if rest.starts_with(r"\\[") {
        (3, b']', r"\[", r"\]")
    } else if rest.starts_with(r"\[") {
        (2, b']', r"\[", r"\]")
    } else {
        return None;
    };
    let (close_pos, close_len) = find_paired_close_delimiter(bytes, start + open_len, close_byte)?;
    let inner = &raw[start + open_len..close_pos];
    if inner.trim().is_empty() {
        return None;
    }
    out.push_str(norm_open);
    out.push_str(inner);
    out.push_str(norm_close);
    Some(close_pos + close_len)
}

/// Normalizes paired escaped math delimiters (`\\(...\\)` → `\(...\)` and `\\[...\\]` → `\[...\]`)
/// across plain text and math blocks while leaving unpaired escapes, `$$...$$`, and non-math code
/// fences untouched.
#[must_use]
pub fn normalize_math_delimiters(raw: &str) -> String {
    if !raw.contains(r"\\(")
        && !raw.contains(r"\\)")
        && !raw.contains(r"\\[")
        && !raw.contains(r"\\]")
    {
        return raw.to_string();
    }
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if (i == 0 || bytes[i - 1] == b'\n')
            && let Some(fence_end) = try_skip_non_math_code_fence(raw, i)
        {
            out.push_str(&raw[i..fence_end]);
            i = fence_end;
            continue;
        }
        if bytes[i] == b'$'
            && !is_escaped_byte_at(bytes, i)
            && let Some(end) = find_closed_double_dollar_end(raw, bytes, i)
        {
            out.push_str(&raw[i..end]);
            i = end;
            continue;
        }
        if bytes[i] == b'\\'
            && !is_escaped_byte_at(bytes, i)
            && let Some(next_i) = try_copy_paired_delimiter(raw, bytes, i, &mut out)
        {
            i = next_i;
            continue;
        }
        let ch = raw[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

pub(crate) fn normalize_web_whitespace(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push('\n');
            }
            '\u{2028}' | '\u{2029}' => out.push('\n'),
            '\u{00A0}' | '\u{2007}' | '\u{202F}' | '\u{2009}' | '\u{200A}' | '\u{2002}'
            | '\u{2003}' | '\u{3000}' => out.push(' '),
            '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{FEFF}' | '\u{00AD}' => {}
            _ => out.push(ch),
        }
    }
    out
}

fn read_ascii_word(s: &str, start: usize) -> &str {
    let bytes = s.as_bytes();
    let mut i = start.min(bytes.len());
    while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
        i += 1;
    }
    &s[start.min(bytes.len())..i]
}

fn has_double_escaped_latex_command(s: &str) -> bool {
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            let start = i;
            while i < bytes.len() && bytes[i] == b'\\' {
                i += 1;
            }
            if i - start == 2 && is_collapsible_latex_command(read_ascii_word(s, i)) {
                return true;
            }
        } else {
            i += 1;
        }
    }
    false
}

fn is_escaped_punct_byte(b: u8) -> bool {
    matches!(
        b,
        b',' | b';' | b':' | b'!' | b'{' | b'}' | b'|' | b'%' | b'#' | b'$' | b'_' | b'&'
    )
}

fn collapse_double_escaped_backslashes(s: &str) -> String {
    if !s.contains(r"\\") {
        return s.to_string();
    }
    let has_double_cmd = has_double_escaped_latex_command(s);
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] != b'\\' {
            let ch = s[i..].chars().next().unwrap_or('\0');
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        let run_start = i;
        while i < bytes.len() && bytes[i] == b'\\' {
            i += 1;
        }
        let bs_count = i - run_start;
        if bs_count == 2 {
            let cmd = read_ascii_word(s, i);
            let next_is_punct = bytes.get(i).copied().is_some_and(is_escaped_punct_byte);
            if is_collapsible_latex_command(cmd) || (has_double_cmd && next_is_punct) {
                out.push('\\');
            } else {
                out.push_str(r"\\");
            }
        } else if bs_count == 4 && has_double_cmd {
            out.push_str(r"\\");
        } else {
            for _ in 0..bs_count {
                out.push('\\');
            }
        }
    }
    out
}

fn clean_irregular_formula_line_breaks(s: &str, _display_mode: bool) -> String {
    let lines: Vec<&str> = s
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if lines.is_empty() {
        return String::new();
    }
    let sep = if s.contains(r"\begin{") { "\n" } else { " " };
    lines.join(sep)
}

/// Renders a LaTeX math equation into a cached shared SVG using the active backend.
pub fn render_math_equation_cached(
    latex: &str,
    color: Color,
    display_mode: bool,
) -> Result<Arc<RenderedMathSvg>, MathRenderError> {
    let trimmed = validate_raw_latex_bounds(latex)?;
    let clean_color = color.sanitized();
    let (unwrapped, explicit_display) = strip_math_delimiters(trimmed);
    if explicit_display.is_some() {
        return compile_math_svg_cached(
            &unwrapped,
            clean_color,
            display_mode,
            DEFAULT_MATH_PADDING_PT,
        );
    }
    if crate::math_layout::text_has_mixed_math_delimiters(trimmed) {
        let segments = crate::math_layout::scan_mixed_math_segments(trimmed);
        let has_mixed_or_prose = segments.len() > 1
            || segments.first().is_some_and(|s| {
                s.kind != crate::math_layout::MixedMathSegmentKind::PlainText
                    && (s.range != (0..trimmed.len()) || s.inner_range != s.range)
            });
        if has_mixed_or_prose
            && segments.iter().any(|s| {
                matches!(
                    s.kind,
                    crate::math_layout::MixedMathSegmentKind::InlineMath
                        | crate::math_layout::MixedMathSegmentKind::DisplayMath
                )
            })
        {
            return crate::math_layout::render_mixed_text_math_svg(
                trimmed,
                clean_color,
                display_mode,
            )
            .map(Arc::new);
        }
    }
    compile_math_svg_cached(trimmed, clean_color, display_mode, DEFAULT_MATH_PADDING_PT)
}

/// Returns `true` when `inner` compiles cleanly as a standalone LaTeX or `mhchem` formula.
///
/// Hits the thread-local SVG cache so repeated validation while typing stays lightweight.
#[must_use]
pub fn is_valid_math_segment(inner: &str, display_mode: bool) -> bool {
    let trimmed = inner.trim();
    if trimmed.is_empty() {
        return false;
    }
    let padding = if display_mode {
        DEFAULT_MATH_PADDING_PT
    } else {
        INLINE_MATH_PADDING_PT
    };
    compile_math_svg_cached(trimmed, Color::BLACK, display_mode, padding).is_ok()
}

/// Renders a LaTeX math equation into self-contained vector SVG using the active backend.
pub fn render_math_equation(
    latex: &str,
    color: Color,
    display_mode: bool,
) -> Result<RenderedMathSvg, MathRenderError> {
    let req = MathRenderRequest {
        latex,
        color,
        display_mode,
    };
    RatexBackend.render_svg(&req)
}

/// Strips a single enclosing math delimiter (`$$...$$`, `\[...\]`, `\(...\)`, `$...$`, or a
/// ```` ```latex ```` / ```` ```tex ```` / ```` ```math ```` fenced block) from `raw`.
///
/// Returns `(inner_or_trimmed, Some(display_mode))` when an outer math delimiter was removed, or
/// `(normalized_trimmed, None)` otherwise.
pub fn strip_math_delimiters(raw: &str) -> (String, Option<bool>) {
    let normalized = normalize_math_delimiters(&normalize_web_whitespace(raw));
    let trimmed = normalized.trim();
    if trimmed.is_empty() {
        return (String::new(), None);
    }

    if let Some(fenced_inner) = strip_markdown_math_fence(trimmed) {
        if let Some((inner, _)) = strip_outer_math_brackets(fenced_inner) {
            return (inner.to_string(), Some(true));
        }
        return (fenced_inner.to_string(), Some(true));
    }
    if let Some((inner, display_mode)) = strip_outer_math_brackets(trimmed) {
        return (inner.to_string(), Some(display_mode));
    }
    (trimmed.to_string(), None)
}

/// Returns a validated LaTeX formula when pasted clipboard text represents a standalone formula.
pub fn detect_pasted_latex_formula(raw: &str) -> Option<DetectedLatexFormula> {
    let trimmed_raw = raw.trim();
    if trimmed_raw.is_empty() || looks_like_non_math_text(trimmed_raw) {
        return None;
    }
    if validate_latex_input(trimmed_raw).is_err() {
        return None;
    }

    let (candidate, explicit_display) = strip_math_delimiters(trimmed_raw);
    if candidate.is_empty() || looks_like_non_math_text(&candidate) {
        return None;
    }

    let display_mode = match explicit_display {
        Some(display) => {
            if !display && trimmed_raw.starts_with('$') && is_single_dollar_non_math(&candidate) {
                return None;
            }
            display
        }
        None => {
            if !has_recognized_math_command(&candidate) || has_prose_words(&candidate) {
                return None;
            }
            true
        }
    };

    compile_math_svg_cached(
        &candidate,
        Color::BLACK,
        display_mode,
        DEFAULT_MATH_PADDING_PT,
    )
    .ok()?;

    Some(DetectedLatexFormula {
        latex: candidate,
        display_mode,
    })
}

pub(crate) const fn style_for_display(display_mode: bool) -> MathStyle {
    if display_mode {
        MathStyle::Display
    } else {
        MathStyle::Text
    }
}

fn strip_markdown_math_fence(trimmed: &str) -> Option<&str> {
    let rest = trimmed.strip_prefix("```")?;
    let first_nl = rest.find('\n')?;
    let lang = rest[..first_nl].trim();
    if !matches!(
        lang.to_ascii_lowercase().as_str(),
        "latex" | "tex" | "math" | "mhchem" | "chem"
    ) {
        return None;
    }
    let after_open = &rest[first_nl + 1..];
    let last_nl = after_open.rfind('\n')?;
    if after_open[last_nl + 1..].trim() != "```" {
        return None;
    }
    let inner = after_open[..last_nl].trim();
    if inner.is_empty() || inner.contains("```") {
        return None;
    }
    Some(inner)
}

fn strip_outer_math_brackets(trimmed: &str) -> Option<(&str, bool)> {
    if let Some(inner) = strip_wrapped_tokens(trimmed, "$$", "$$")
        && !contains_unescaped_token(inner, "$$")
    {
        return Some((inner, true));
    }
    if let Some(inner) = strip_wrapped_tokens(trimmed, r"\\[", r"\\]")
        && !contains_unescaped_token(inner, r"\\]")
    {
        return Some((inner, true));
    }
    if let Some(inner) = strip_wrapped_tokens(trimmed, r"\[", r"\]")
        && !contains_unescaped_token(inner, r"\]")
    {
        return Some((inner, true));
    }
    if let Some(inner) = strip_wrapped_tokens(trimmed, r"\\(", r"\\)")
        && !contains_unescaped_token(inner, r"\\)")
    {
        return Some((inner, false));
    }
    if let Some(inner) = strip_wrapped_tokens(trimmed, r"\(", r"\)")
        && !contains_unescaped_token(inner, r"\)")
    {
        return Some((inner, false));
    }
    if !trimmed.starts_with("$$")
        && let Some(inner) = strip_wrapped_tokens(trimmed, "$", "$")
        && !contains_unescaped_token(inner, "$")
    {
        return Some((inner, false));
    }
    None
}

fn strip_wrapped_tokens<'a>(s: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let rest = s.strip_prefix(open)?;
    let inner = rest.strip_suffix(close)?.trim();
    (!inner.is_empty()).then_some(inner)
}

fn contains_unescaped_token(s: &str, token: &str) -> bool {
    s.match_indices(token).any(|(idx, _)| {
        let preceding_backslashes = s[..idx].bytes().rev().take_while(|&b| b == b'\\').count();
        preceding_backslashes.is_multiple_of(2)
    })
}

pub(crate) fn looks_like_non_math_text(trimmed: &str) -> bool {
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("www.")
        || lower.starts_with("data:")
        || lower.starts_with("<svg")
    {
        return true;
    }
    let b = trimmed.as_bytes();
    if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/') {
        return true;
    }
    if trimmed.starts_with(r"\\") {
        let word = read_ascii_word(trimmed, 2);
        return !is_collapsible_latex_command(word)
            && b.get(2).is_some_and(u8::is_ascii_alphanumeric);
    }
    false
}

fn is_single_dollar_non_math(inner: &str) -> bool {
    if inner.contains("\n\n") {
        return true;
    }
    !inner.chars().any(|ch| {
        ch.is_ascii_alphabetic() || matches!(ch, '\\' | '^' | '_' | '=' | '+' | '-' | '*' | '/')
    })
}

pub(crate) fn has_recognized_math_command(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            if bytes.get(i + 1) == Some(&b'\\')
                && is_collapsible_latex_command(read_ascii_word(text, i + 2))
            {
                i += 1;
            }
            i += 1;
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                i += 1;
            }
            if i > start {
                let cmd = &text[start..i];
                if is_recognized_math_command(cmd) {
                    return true;
                }
            } else if i < bytes.len() {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    false
}

pub(crate) fn is_collapsible_latex_command(cmd: &str) -> bool {
    is_recognized_math_command(cmd)
        || is_text_arg_command(cmd)
        || matches!(
            cmd,
            "quad"
                | "qquad"
                | "big"
                | "Big"
                | "bigg"
                | "Bigg"
                | "dot"
                | "ddot"
                | "acute"
                | "grave"
                | "check"
                | "breve"
                | "tbinom"
                | "dbinom"
                | "stackrel"
                | "limits"
                | "nolimits"
                | "displaystyle"
                | "textstyle"
                | "scriptstyle"
                | "vdots"
                | "ddots"
                | "ast"
                | "star"
                | "circ"
                | "bullet"
                | "oplus"
                | "otimes"
                | "odot"
                | "setminus"
                | "ni"
                | "nexists"
                | "neg"
                | "lnot"
                | "land"
                | "lor"
                | "wedge"
                | "vee"
                | "gets"
                | "uparrow"
                | "downarrow"
                | "nearrow"
                | "searrow"
                | "ll"
                | "gg"
                | "prec"
                | "succ"
                | "aleph"
                | "wp"
                | "prime"
                | "degree"
                | "cot"
                | "sec"
                | "csc"
                | "arcsin"
                | "arccos"
                | "arctan"
                | "sinh"
                | "cosh"
                | "tanh"
                | "gcd"
                | "arg"
                | "deg"
                | "dim"
                | "hom"
                | "ker"
                | "Pr"
                | "bm"
                | "boldsymbol"
                | "pmb"
                | "mathsf"
                | "mathtt"
                | "bcancel"
                | "xcancel"
                | "sout"
                | "overbrace"
                | "underbrace"
                | "not"
                | "mod"
                | "bmod"
                | "pmod"
                | "pod"
                | "phantom"
                | "hphantom"
                | "vphantom"
                | "hspace"
                | "vspace"
                | "hline"
                | "tag"
                | "notag"
                | "nonumber"
        )
}

fn is_recognized_math_command(cmd: &str) -> bool {
    matches!(
        cmd,
        "frac"
            | "dfrac"
            | "tfrac"
            | "cfrac"
            | "sqrt"
            | "sum"
            | "prod"
            | "int"
            | "iint"
            | "iiint"
            | "oint"
            | "lim"
            | "limsup"
            | "liminf"
            | "begin"
            | "end"
            | "left"
            | "right"
            | "binom"
            | "overset"
            | "underset"
            | "overline"
            | "underline"
            | "widehat"
            | "widetilde"
            | "vec"
            | "hat"
            | "bar"
            | "tilde"
            | "mathbf"
            | "mathrm"
            | "mathit"
            | "mathbb"
            | "mathcal"
            | "mathfrak"
            | "operatorname"
            | "boxed"
            | "cancel"
            | "alpha"
            | "beta"
            | "gamma"
            | "delta"
            | "epsilon"
            | "varepsilon"
            | "zeta"
            | "eta"
            | "theta"
            | "vartheta"
            | "iota"
            | "kappa"
            | "lambda"
            | "mu"
            | "nu"
            | "xi"
            | "pi"
            | "varpi"
            | "rho"
            | "varrho"
            | "sigma"
            | "varsigma"
            | "tau"
            | "upsilon"
            | "phi"
            | "varphi"
            | "chi"
            | "psi"
            | "omega"
            | "Gamma"
            | "Delta"
            | "Theta"
            | "Lambda"
            | "Xi"
            | "Pi"
            | "Sigma"
            | "Upsilon"
            | "Phi"
            | "Psi"
            | "Omega"
            | "pm"
            | "mp"
            | "times"
            | "div"
            | "cdot"
            | "cdots"
            | "ldots"
            | "le"
            | "leq"
            | "ge"
            | "geq"
            | "ne"
            | "neq"
            | "approx"
            | "equiv"
            | "sim"
            | "simeq"
            | "cong"
            | "propto"
            | "subset"
            | "subseteq"
            | "supset"
            | "supseteq"
            | "in"
            | "notin"
            | "cup"
            | "cap"
            | "emptyset"
            | "varnothing"
            | "infty"
            | "partial"
            | "nabla"
            | "forall"
            | "exists"
            | "to"
            | "rightarrow"
            | "leftarrow"
            | "leftrightarrow"
            | "Rightarrow"
            | "Leftarrow"
            | "Leftrightarrow"
            | "mapsto"
            | "implies"
            | "iff"
            | "sin"
            | "cos"
            | "tan"
            | "log"
            | "ln"
            | "exp"
            | "det"
            | "max"
            | "min"
            | "sup"
            | "inf"
            | "angle"
            | "perp"
            | "parallel"
            | "triangle"
            | "hbar"
            | "ell"
            | "Re"
            | "Im"
            | "ce"
            | "pu"
    )
}

fn is_text_arg_command(cmd: &str) -> bool {
    matches!(
        cmd,
        "text"
            | "mathrm"
            | "operatorname"
            | "begin"
            | "end"
            | "textbf"
            | "textit"
            | "textrm"
            | "ce"
            | "pu"
            | "color"
            | "textcolor"
    )
}

pub(crate) fn skip_balanced_braces_from(bytes: &[u8], start: usize) -> usize {
    let mut i = start;
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
        i += 1;
    }
    if i >= bytes.len() || bytes[i] != b'{' {
        return i;
    }
    let mut depth = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i = (i + 2).min(bytes.len());
            continue;
        }
        if bytes[i] == b'{' {
            depth += 1;
        } else if bytes[i] == b'}' {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return i + 1;
            }
        }
        i += 1;
    }
    bytes.len()
}

fn has_prose_words(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0usize;
    let mut consec_len_ge3 = 0usize;
    let mut total_len_ge4 = 0usize;
    let mut separated_by_spaces_only = false;

    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' {
            if bytes.get(i + 1) == Some(&b'\\')
                && is_collapsible_latex_command(read_ascii_word(text, i + 2))
            {
                i += 1;
            }
            i += 1;
            let cmd_start = i;
            while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                i += 1;
            }
            if i > cmd_start {
                let cmd = &text[cmd_start..i];
                if is_text_arg_command(cmd) {
                    i = skip_balanced_braces_from(bytes, i);
                    if cmd == "textcolor" {
                        i = skip_balanced_braces_from(bytes, i);
                    }
                }
            } else if i < bytes.len() {
                i += 1;
            }
            consec_len_ge3 = 0;
            separated_by_spaces_only = false;
            continue;
        }
        if b.is_ascii_alphabetic() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                i += 1;
            }
            let word_len = i - start;
            if word_len >= 4 {
                total_len_ge4 += 1;
                if total_len_ge4 > 2 {
                    return true;
                }
            }
            if word_len >= 3 {
                consec_len_ge3 = if separated_by_spaces_only {
                    consec_len_ge3 + 1
                } else {
                    1
                };
                if consec_len_ge3 >= 3 {
                    return true;
                }
            } else {
                consec_len_ge3 = 0;
            }
            separated_by_spaces_only = false;
            continue;
        }
        if matches!(b, b' ' | b'\t') {
            separated_by_spaces_only = consec_len_ge3 > 0;
        } else {
            consec_len_ge3 = 0;
            separated_by_spaces_only = false;
        }
        i += 1;
    }
    false
}

/// Stricter prose detector used before promoting an entire undelimited text block to display math.
///
/// Rejects if any bare alphabetic word has length >= 4, or if two consecutive bare alphabetic words
/// separated only by spaces/tabs include at least one word of length >= 3.
pub(crate) fn has_bare_prose_words(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0usize;
    let mut prev_word_len: Option<usize> = None;
    let mut separated_by_spaces_only = false;

    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' {
            if bytes.get(i + 1) == Some(&b'\\')
                && is_collapsible_latex_command(read_ascii_word(text, i + 2))
            {
                i += 1;
            }
            i += 1;
            let cmd_start = i;
            while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                i += 1;
            }
            if i > cmd_start {
                let cmd = &text[cmd_start..i];
                if is_text_arg_command(cmd) {
                    i = skip_balanced_braces_from(bytes, i);
                    if cmd == "textcolor" {
                        i = skip_balanced_braces_from(bytes, i);
                    }
                }
            } else if i < bytes.len() {
                i += 1;
            }
            prev_word_len = None;
            separated_by_spaces_only = false;
            continue;
        }
        if b.is_ascii_alphabetic() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                i += 1;
            }
            let word_len = i - start;
            if word_len >= 4 {
                return true;
            }
            if separated_by_spaces_only
                && let Some(prev_len) = prev_word_len
                && (prev_len >= 3 || word_len >= 3)
            {
                return true;
            }
            prev_word_len = Some(word_len);
            separated_by_spaces_only = false;
            continue;
        }
        if matches!(b, b' ' | b'\t') {
            separated_by_spaces_only = prev_word_len.is_some();
        } else {
            prev_word_len = None;
            separated_by_spaces_only = false;
        }
        i += 1;
    }
    false
}

type MathSvgCacheKey = (String, [u8; 4], bool, u16);
type MathSvgCacheEntry = (
    MathSvgCacheKey,
    Result<Arc<RenderedMathSvg>, MathRenderError>,
);

thread_local! {
    static MATH_SVG_CACHE: RefCell<VecDeque<MathSvgCacheEntry>> =
        const { RefCell::new(VecDeque::new()) };
}

fn prepare_validated_latex(latex: &str, display_mode: bool) -> Result<String, MathRenderError> {
    let raw_trimmed = validate_raw_latex_bounds(latex)?;
    let preprocessed = preprocess_latex_formula(raw_trimmed, display_mode);
    let validated = validate_latex_input(&preprocessed)?;
    Ok(validated.to_string())
}

fn compile_math_svg_uncached_validated(
    trimmed: &str,
    color: Color,
    display_mode: bool,
    padding_pt: f64,
) -> Result<RenderedMathSvg, MathRenderError> {
    let clean_color = color.sanitized();
    let style = style_for_display(display_mode);
    let safe_pad = if padding_pt.is_finite() {
        padding_pt.clamp(0.0, 32.0)
    } else {
        DEFAULT_MATH_PADDING_PT
    };
    let (raw_svg, baseline_fraction) = compile_with_ratex(trimmed, clean_color, style, safe_pad)?;
    let info = normalize_and_validate_svg(&raw_svg.into_bytes(), MAX_IMAGE_SVG_BYTES)
        .map_err(|err| MathRenderError::RenderFailed(format!("Generated SVG invalid: {err}")))?;
    let baseline_from_top = if info.intrinsic_height.is_finite() && info.intrinsic_height > 0.0 {
        (info.intrinsic_height * baseline_fraction).clamp(0.0, info.intrinsic_height)
    } else {
        0.0
    };
    Ok(RenderedMathSvg {
        svg_bytes: info.svg_bytes,
        intrinsic_width: info.intrinsic_width,
        intrinsic_height: info.intrinsic_height,
        baseline_from_top,
    })
}

#[allow(dead_code)]
pub(crate) fn compile_math_svg_uncached(
    latex: &str,
    color: Color,
    display_mode: bool,
    padding_pt: f64,
) -> Result<RenderedMathSvg, MathRenderError> {
    let prepared = prepare_validated_latex(latex, display_mode)?;
    compile_math_svg_uncached_validated(&prepared, color, display_mode, padding_pt)
}

pub(crate) fn compile_math_svg_cached(
    latex: &str,
    color: Color,
    display_mode: bool,
    padding_pt: f64,
) -> Result<Arc<RenderedMathSvg>, MathRenderError> {
    let prepared = prepare_validated_latex(latex, display_mode)?;
    let clean_color = color.sanitized();
    let safe_pad = if padding_pt.is_finite() {
        padding_pt.clamp(0.0, 32.0)
    } else {
        DEFAULT_MATH_PADDING_PT
    };
    let key: MathSvgCacheKey = (
        prepared.clone(),
        clean_color.to_rgba8(),
        display_mode,
        (safe_pad * 10.0).round() as u16,
    );
    if let Some(hit) = MATH_SVG_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if let Some(pos) = cache.iter().position(|(k, _)| k == &key)
            && let Some(entry) = cache.remove(pos)
        {
            let val = entry.1.clone();
            cache.push_back(entry);
            return Some(val);
        }
        None
    }) {
        return hit;
    }
    let compiled =
        compile_math_svg_uncached_validated(&prepared, clean_color, display_mode, safe_pad)
            .map(Arc::new);
    MATH_SVG_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if cache.len() >= MATH_SVG_CACHE_CAPACITY {
            cache.pop_front();
        }
        cache.push_back((key, compiled.clone()));
    });
    compiled
}

impl MathRenderBackend for RatexBackend {
    fn render_svg(&self, req: &MathRenderRequest<'_>) -> Result<RenderedMathSvg, MathRenderError> {
        render_math_equation_cached(req.latex, req.color, req.display_mode)
            .map(|compiled| (*compiled).clone())
    }
}

fn compile_with_ratex(
    trimmed_latex: &str,
    color: Color,
    style: MathStyle,
    padding_pt: f64,
) -> Result<(String, f64), MathRenderError> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            compile_with_ratex_inner(trimmed_latex, color, style, padding_pt)
        }))
        .unwrap_or_else(|_| {
            Err(MathRenderError::RenderFailed(
                "Could not render this LaTeX expression safely.".to_string(),
            ))
        })
    }
    #[cfg(target_arch = "wasm32")]
    {
        compile_with_ratex_inner(trimmed_latex, color, style, padding_pt)
    }
}

fn compile_with_ratex_inner(
    trimmed_latex: &str,
    color: Color,
    style: MathStyle,
    padding_pt: f64,
) -> Result<(String, f64), MathRenderError> {
    let ast = parse(trimmed_latex)
        .map_err(|err| MathRenderError::ParseFailed(clean_ratex_error(&err.to_string())))?;

    let opts = LayoutOptions {
        style,
        color: RatexColor::new(color.r, color.g, color.b, color.a),
        ..LayoutOptions::default()
    };
    let layout_box = layout(&ast, &opts);
    validate_layout(&layout_box)
        .map_err(|err| MathRenderError::RenderFailed(clean_ratex_error(&err)))?;

    let display_list = to_display_list(&layout_box);
    if display_list.items.is_empty() {
        return Err(MathRenderError::EmptyInput);
    }

    let em = DEFAULT_MATH_FONT_SIZE_PT;
    let vb_h = (display_list.height + display_list.depth) * em + 2.0 * padding_pt;
    let baseline_fraction = if vb_h.is_finite() && vb_h > 0.0 {
        ((padding_pt + display_list.height * em) / vb_h).clamp(0.0, 1.0)
    } else {
        0.8
    };

    let svg_opts = SvgOptions {
        font_size: DEFAULT_MATH_FONT_SIZE_PT,
        padding: padding_pt,
        embed_glyphs: true,
        font_dir: String::new(),
        ..SvgOptions::default()
    };
    let svg = render_to_svg_with_color_syntax(&display_list, &svg_opts, SvgColorSyntax::Rgb);
    if svg.is_empty() {
        return Err(MathRenderError::RenderFailed(
            "Equation rendered to empty output.".to_string(),
        ));
    }
    Ok((svg, baseline_fraction))
}

fn clean_ratex_error(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|ch| !ch.is_control() || *ch == ' ')
        .take(220)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "Invalid LaTeX equation syntax.".to_string()
    } else {
        trimmed.to_string()
    }
}

fn is_blocked_command(cmd: &str) -> bool {
    matches!(
        cmd,
        "verb"
            | "def"
            | "gdef"
            | "edef"
            | "xdef"
            | "let"
            | "newcommand"
            | "renewcommand"
            | "providecommand"
            | "DeclareMathOperator"
            | "global"
            | "long"
            | "outer"
    )
}

pub(crate) fn validate_raw_latex_bounds(raw: &str) -> Result<&str, MathRenderError> {
    if raw.len() > MAX_MATH_LATEX_BYTES {
        return Err(MathRenderError::InputTooLong);
    }
    let mut char_count = 0usize;
    for ch in raw.chars() {
        char_count += 1;
        if char_count > MAX_MATH_LATEX_CHARS {
            return Err(MathRenderError::InputTooLong);
        }
        if ch.is_control() && !matches!(ch, '\n' | '\r' | '\t') {
            return Err(MathRenderError::UnsupportedConstruct(
                "Control characters are not allowed in equations.".to_string(),
            ));
        }
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(MathRenderError::EmptyInput);
    }
    Ok(trimmed)
}

pub(crate) fn validate_latex_input(raw: &str) -> Result<&str, MathRenderError> {
    let trimmed = validate_raw_latex_bounds(raw)?;
    scan_latex_limits(trimmed)?;
    Ok(trimmed)
}

fn scan_latex_limits(trimmed: &str) -> Result<(), MathRenderError> {
    let mut brace_depth = 0usize;
    let mut leftright_depth = 0usize;
    let mut env_depth = 0usize;
    let mut command_count = 0usize;
    let mut pmb_count = 0usize;
    let mut chars = trimmed.char_indices().peekable();

    while let Some((idx, ch)) = chars.next() {
        match ch {
            '{' => {
                brace_depth += 1;
                check_nesting(brace_depth, leftright_depth, env_depth)?;
            }
            '}' => {
                brace_depth = brace_depth.saturating_sub(1);
            }
            '\\' => {
                command_count += 1;
                if command_count > MAX_MATH_COMMANDS {
                    return Err(MathRenderError::TooManyCommands);
                }
                let Some((_, next_ch)) = chars.peek().copied() else {
                    break;
                };
                if !next_ch.is_ascii_alphabetic() {
                    chars.next();
                    continue;
                }
                let cmd_start = idx + 1;
                let mut cmd_end = cmd_start;
                while let Some(&(next_idx, letter)) = chars.peek() {
                    if letter.is_ascii_alphabetic() {
                        cmd_end = next_idx + 1;
                        chars.next();
                    } else {
                        break;
                    }
                }
                let cmd = &trimmed[cmd_start..cmd_end];
                if is_blocked_command(cmd) {
                    return Err(MathRenderError::UnsupportedConstruct(format!(
                        "Unsupported LaTeX command `\\{cmd}`."
                    )));
                }
                if cmd == "pmb" {
                    pmb_count += 1;
                    if pmb_count > MAX_PMB_COMMANDS {
                        return Err(MathRenderError::UnsupportedConstruct(
                            "Too many \\pmb commands in one equation.".to_string(),
                        ));
                    }
                }
                match cmd {
                    "left" => {
                        leftright_depth += 1;
                        check_nesting(brace_depth, leftright_depth, env_depth)?;
                    }
                    "right" => {
                        leftright_depth = leftright_depth.saturating_sub(1);
                    }
                    "begin" => {
                        env_depth += 1;
                        check_nesting(brace_depth, leftright_depth, env_depth)?;
                    }
                    "end" => {
                        env_depth = env_depth.saturating_sub(1);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn check_nesting(
    brace_depth: usize,
    leftright_depth: usize,
    env_depth: usize,
) -> Result<(), MathRenderError> {
    if brace_depth > MAX_MATH_NESTING_DEPTH
        || leftright_depth > MAX_MATH_NESTING_DEPTH
        || env_depth > MAX_MATH_NESTING_DEPTH
        || brace_depth
            .saturating_add(leftright_depth)
            .saturating_add(env_depth)
            > MAX_MATH_NESTING_DEPTH.saturating_mul(2)
    {
        Err(MathRenderError::NestingTooDeep)
    } else {
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::sync::Arc;

    use papercraft_doc::{Document, MathEquation, PageImage};

    use super::*;
    use crate::export::{export_notebook_pdf, render_document_svg};
    use crate::render_document;
    use crate::svg::{
        parse_svg_tree, render_svg_to_rgba_premultiplied, tree_is_pdf_vector_compatible,
    };

    #[test]
    fn renders_common_equations_in_display_and_inline_modes() {
        let cases = [
            r"x^2 + y^2 = z^2",
            r"\frac{-b \pm \sqrt{b^2 - 4ac}}{2a}",
            r"\int_0^\infty e^{-x^2}\,dx = \frac{\sqrt{\pi}}{2}",
            r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}",
        ];
        for latex in cases {
            let disp = render_math_equation(latex, Color::BLACK, true).expect("display render");
            let inline = render_math_equation(latex, Color::BLACK, false).expect("inline render");
            assert!(disp.intrinsic_width > 4.0 && disp.intrinsic_height > 4.0);
            assert!(inline.intrinsic_width > 4.0 && inline.intrinsic_height > 4.0);

            let tree = parse_svg_tree(&disp.svg_bytes).expect("SVG parses with usvg");
            assert!(
                tree_is_pdf_vector_compatible(&tree),
                "equation SVG must be pure PDF vector compatible for `{latex}`"
            );
        }
    }

    #[test]
    fn recoloring_changes_rendered_svg_pixel_channels_accurately() {
        let red = Color::from_rgba8(0xE1, 0x1D, 0x48, 0xFF);
        let blue = Color::from_rgba8(0x25, 0x63, 0xEB, 0xFF);

        let red_svg = render_math_equation(r"\frac{x}{y}", red, true).expect("red render");
        let blue_svg = render_math_equation(r"\frac{x}{y}", blue, true).expect("blue render");

        let w = (red_svg.intrinsic_width.ceil() as u32).clamp(16, 512);
        let h = (red_svg.intrinsic_height.ceil() as u32).clamp(16, 512);
        let red_px = render_svg_to_rgba_premultiplied(&red_svg.svg_bytes, w, h, None)
            .expect("red rasterize");
        let blue_px = render_svg_to_rgba_premultiplied(&blue_svg.svg_bytes, w, h, None)
            .expect("blue rasterize");

        assert!(
            red_px
                .as_chunks::<4>()
                .0
                .iter()
                .any(|px| px[3] > 200 && px[0] > 180 && px[2] < 100),
            "expected visibly red opaque pixels"
        );
        assert!(
            blue_px
                .as_chunks::<4>()
                .0
                .iter()
                .any(|px| px[3] > 200 && px[2] > 180 && px[0] < 80),
            "expected visibly blue opaque pixels"
        );
    }

    #[test]
    fn math_equations_export_cleanly_to_pdf_svg_and_png() {
        let color = Color::from_rgba8(29, 78, 216, 255);
        let latex = r"\sum_{i=1}^{n} i = \frac{n(n+1)}{2}";
        let rendered = render_math_equation(latex, color, true).expect("render equation");

        let mut doc = Document::new(794, 1123);
        doc.images.push(Arc::new(PageImage {
            x: 120.0,
            y: 160.0,
            width: rendered.intrinsic_width * 1.5,
            height: rendered.intrinsic_height * 1.5,
            angle_degrees: 5.0,
            pixel_width: rendered.intrinsic_width.round() as u32,
            pixel_height: rendered.intrinsic_height.round() as u32,
            svg_bytes: Arc::new(rendered.svg_bytes),
            math: Some(MathEquation {
                latex: latex.to_string(),
                color,
                display_mode: true,
            }),
            ..PageImage::default()
        }));
        doc.sync_active_to_pages();

        let pdf = export_notebook_pdf(&doc);
        let pdf_text = String::from_utf8_lossy(&pdf);
        assert!(pdf.starts_with(b"%PDF-1.4"));
        assert!(
            !pdf_text.contains("/Subtype /Image"),
            "math equations must export as pure PDF vector paths without raster image fallback"
        );

        let svg = render_document_svg(&doc);
        assert!(svg.contains("<path"));
        assert!(!svg.contains("data:image/png;base64,"));

        let surface = render_document(&doc, None);
        let png = surface.encode_png().expect("encode png");
        assert!(!png.is_empty());
    }

    #[test]
    fn hostile_and_invalid_inputs_return_errors_without_panicking() {
        assert_eq!(
            render_math_equation("   \n\t ", Color::BLACK, true),
            Err(MathRenderError::EmptyInput)
        );
        assert_eq!(
            render_math_equation("{}", Color::BLACK, true),
            Err(MathRenderError::EmptyInput)
        );
        assert_eq!(
            render_math_equation(&"x".repeat(MAX_MATH_LATEX_CHARS + 1), Color::BLACK, true),
            Err(MathRenderError::InputTooLong)
        );
        let deep_braces = format!("{}x{}", "{".repeat(40), "}".repeat(40));
        assert_eq!(
            render_math_equation(&deep_braces, Color::BLACK, true),
            Err(MathRenderError::NestingTooDeep)
        );
        let deep_lr = format!("{}x{}", r"\left(".repeat(40), r"\right)".repeat(40));
        assert_eq!(
            render_math_equation(&deep_lr, Color::BLACK, true),
            Err(MathRenderError::NestingTooDeep)
        );
        assert!(matches!(
            render_math_equation(r"\verb😀x😀", Color::BLACK, true),
            Err(MathRenderError::UnsupportedConstruct(_))
        ));
        assert!(matches!(
            render_math_equation(r"\def\a{\a}\a", Color::BLACK, true),
            Err(MathRenderError::UnsupportedConstruct(_))
        ));
        assert!(matches!(
            render_math_equation("x\0y", Color::BLACK, true),
            Err(MathRenderError::UnsupportedConstruct(_))
        ));
        assert!(matches!(
            render_math_equation(r"\frac{1", Color::BLACK, true),
            Err(MathRenderError::ParseFailed(_))
        ));
        assert!(matches!(
            render_math_equation(
                &r"\alpha ".repeat(MAX_MATH_COMMANDS + 10),
                Color::BLACK,
                true
            ),
            Err(MathRenderError::TooManyCommands)
        ));
    }

    #[test]
    fn strip_and_detect_pasted_latex_formulas_handles_delimiters_bare_math_and_false_positives() {
        assert_eq!(
            strip_math_delimiters(r"$$ \frac{a}{b} $$"),
            (r"\frac{a}{b}".to_string(), Some(true))
        );
        assert_eq!(
            strip_math_delimiters(r"\[ x^2 + y^2 = r^2 \]"),
            (r"x^2 + y^2 = r^2".to_string(), Some(true))
        );
        assert_eq!(
            strip_math_delimiters(r"\( E = mc^2 \)"),
            (r"E = mc^2".to_string(), Some(false))
        );
        assert_eq!(
            strip_math_delimiters("$E = mc^2$"),
            ("E = mc^2".to_string(), Some(false))
        );
        assert_eq!(
            strip_math_delimiters("```latex\n\\int_0^1 x^2\\,dx\n```"),
            (r"\int_0^1 x^2\,dx".to_string(), Some(true))
        );
        assert_eq!(
            strip_math_delimiters(r"\int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}"),
            (
                r"\int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}".to_string(),
                None
            )
        );

        let bare_integral =
            detect_pasted_latex_formula(r"\int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}")
                .expect("bare integral");
        assert!(bare_integral.display_mode);
        assert_eq!(
            bare_integral.latex,
            r"\int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}"
        );

        let inline_math = detect_pasted_latex_formula("$E = mc^2$").expect("inline math");
        assert!(!inline_math.display_mode);
        assert_eq!(inline_math.latex, "E = mc^2");

        let matrix = detect_pasted_latex_formula(r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}")
            .expect("matrix");
        assert!(matrix.display_mode);

        let labeled = detect_pasted_latex_formula(r"\text{Area} = \pi r^2").expect("text macro");
        assert!(labeled.display_mode);

        for non_math in [
            "",
            "Plain pasted note",
            "https://example.com/a/b",
            "www.rust-lang.org",
            r"C:\Users\alpha\notes.txt",
            r"\\server\share\alpha.txt",
            "$100",
            "$5 and $10",
            "$100$",
            "$5.99$",
            r"Integrate using the formula \int_0^1 x dx",
            r"\frac{1",
        ] {
            assert!(
                detect_pasted_latex_formula(non_math).is_none(),
                "false positive for {non_math:?}"
            );
        }
    }

    #[test]
    fn preprocess_latex_formula_normalizes_web_spaces_double_escapes_and_line_breaks() {
        let nbsp_and_zwsp =
            "\u{00A0}\\int_0^1\u{200B}\nx^2\u{2009}\\,\u{00A0}dx\r\n\r\n= \n  \\\\frac{1}{3} ";
        assert_eq!(
            preprocess_latex_formula(nbsp_and_zwsp, true),
            r" \int_0^1 x^2 \, dx = \frac{1}{3}".trim_start()
        );

        assert_eq!(
            preprocess_latex_formula(r"\\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}", true),
            r"\frac{-b \pm \sqrt{b^2 - 4ac}}{2a}"
        );
        assert_eq!(
            preprocess_latex_formula(r"\\ce{2H2 + O2 -> 2H2O}", false),
            r"\ce{2H2 + O2 -> 2H2O}"
        );

        // Matrix row breaks stay intact in normal mode and collapse 4->2 in double-escaped mode.
        assert_eq!(
            preprocess_latex_formula(r"\begin{pmatrix}a&b\\c&d\end{pmatrix}", true),
            r"\begin{pmatrix}a&b\\c&d\end{pmatrix}"
        );
        assert_eq!(
            preprocess_latex_formula(
                "\\begin{pmatrix}\n a & b \\\\\n\n c & d \n\\end{pmatrix}",
                true
            ),
            "\\begin{pmatrix}\na & b \\\\\nc & d\n\\end{pmatrix}"
        );
        assert_eq!(
            preprocess_latex_formula(r"\\begin{pmatrix} 1 & 2 \\\\ 3 & 4 \\end{pmatrix}", true),
            r"\begin{pmatrix} 1 & 2 \\ 3 & 4 \end{pmatrix}"
        );

        let compiled = compile_math_svg_cached(
            "\\[\\frac{1}{2}\u{00A0}+\n\n\\\\frac{1}{3}\\]",
            Color::BLACK,
            true,
            DEFAULT_MATH_PADDING_PT,
        );
        assert!(
            compiled.is_err(),
            "outer \\[ \\] is stripped before compile"
        );
        assert!(
            render_math_equation_cached(
                "\\[\n\n\\\\frac{1}{2}\u{00A0}+\n\n\\\\frac{1}{3}\n\n\\]",
                Color::BLACK,
                true
            )
            .is_ok()
        );
        assert!(detect_pasted_latex_formula(r"\\server\share\alpha.txt").is_none());
        assert!(detect_pasted_latex_formula(r"\\frac{1}{2}").is_some());
    }

    #[test]
    fn normalize_math_delimiters_normalizes_inline_and_block_pairs_without_corrupting_text() {
        assert_eq!(
            normalize_math_delimiters(r"\\(E = mc^2\\)"),
            r"\(E = mc^2\)"
        );
        assert_eq!(
            normalize_math_delimiters(r"Mixed \\(a + b\) and \(c + d\\)."),
            r"Mixed \(a + b\) and \(c + d\)."
        );
        assert_eq!(
            normalize_math_delimiters(r"(see \\(x > 0\\))"),
            r"(see \(x > 0\))"
        );
        assert_eq!(
            normalize_math_delimiters(r"\\[x^2 + y^2 = r^2\\]"),
            r"\[x^2 + y^2 = r^2\]"
        );
        assert_eq!(
            normalize_math_delimiters(r"$$\begin{pmatrix} a & b \\[4pt] c & d \end{pmatrix}$$"),
            r"$$\begin{pmatrix} a & b \\[4pt] c & d \end{pmatrix}$$"
        );
        assert_eq!(
            normalize_math_delimiters(r"Normal (hello) and path\\(test)"),
            r"Normal (hello) and path\\(test)"
        );
        assert_eq!(
            normalize_math_delimiters(r"Normal (hello) and tail \\)"),
            r"Normal (hello) and tail \\)"
        );
        assert_eq!(
            normalize_math_delimiters("```python\nx = \"\\\\(a + b\\\\)\"\n```"),
            "```python\nx = \"\\\\(a + b\\\\)\"\n```"
        );
        assert_eq!(
            strip_math_delimiters(r"\\( E = mc^2 \\)"),
            ("E = mc^2".to_string(), Some(false))
        );
        assert_eq!(
            strip_math_delimiters(r"\\( E = mc^2 \)"),
            ("E = mc^2".to_string(), Some(false))
        );
    }
}
