//! Clipboard text payloads that represent local images rather than plain page text.

use std::path::{Path, PathBuf};

use papercraft_doc::base64_decode_bytes_with_limit;

use crate::{MAX_EXTERNAL_IMAGE_BYTES, PaperCraftApp, is_supported_image_path};

fn svg_bytes_from_text(text: &str) -> Option<&[u8]> {
    let start = text.find("<svg")?;
    let after_open = text.get(start + 4..)?;
    let valid_root = after_open
        .chars()
        .next()
        .is_some_and(|ch| ch.is_whitespace() || matches!(ch, '>' | '/'));
    if !valid_root {
        return None;
    }
    if let Some(close) = after_open.find("</svg>") {
        let end = start
            .checked_add(4)?
            .checked_add(close)?
            .checked_add("</svg>".len())?;
        return text.get(start..end).map(str::as_bytes);
    }
    let self_close = after_open.find("/>")?;
    let end = start
        .checked_add(4)?
        .checked_add(self_close)?
        .checked_add(2)?;
    text.get(start..end).map(str::as_bytes)
}

fn percent_decode_bytes(input: &str) -> Option<Vec<u8>> {
    fn hex_nibble(byte: u8) -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    }

    let input = input.as_bytes();
    let mut output = Vec::with_capacity(input.len());
    let mut index = 0_usize;
    while index < input.len() {
        if input[index] == b'%' {
            let hi = hex_nibble(*input.get(index + 1)?)?;
            let lo = hex_nibble(*input.get(index + 2)?)?;
            output.push((hi << 4) | lo);
            index += 3;
        } else {
            output.push(input[index]);
            index += 1;
        }
    }
    Some(output)
}

fn image_bytes_from_data_url(text: &str) -> Option<Vec<u8>> {
    let rest = text.strip_prefix("data:image/")?;
    let (metadata, payload) = rest.split_once(',')?;
    if metadata.ends_with(";base64") {
        return base64_decode_bytes_with_limit(payload, MAX_EXTERNAL_IMAGE_BYTES).ok();
    }
    if metadata.starts_with("svg+xml") {
        return percent_decode_bytes(payload);
    }
    None
}

fn trim_surrounding_quotes(text: &str) -> &str {
    let trimmed = text.trim();
    for quote in ['"', '\''] {
        if let Some(inner) = trimmed
            .strip_prefix(quote)
            .and_then(|value| value.strip_suffix(quote))
        {
            return inner.trim();
        }
    }
    trimmed
}

fn local_image_path_from_text(text: &str) -> Option<PathBuf> {
    let trimmed = trim_surrounding_quotes(text);
    if trimmed.is_empty() {
        return None;
    }
    let (raw_path, is_file_uri) = if let Some(rest) = trimmed.strip_prefix("file://") {
        (rest.strip_prefix("localhost").unwrap_or(rest), true)
    } else {
        (trimmed, false)
    };
    let decoded = if is_file_uri {
        String::from_utf8(percent_decode_bytes(raw_path)?).ok()?
    } else {
        raw_path.to_string()
    };
    let normalized =
        if decoded.len() >= 3 && decoded.as_bytes()[0] == b'/' && decoded.as_bytes()[2] == b':' {
            decoded[1..].to_string()
        } else {
            decoded
        };
    let path = PathBuf::from(normalized);
    if !is_supported_image_path(&path) || !path.is_file() {
        return None;
    }
    Some(path)
}

/// Reads a local clipboard image only after validating its type and allocation budget.
pub(crate) fn read_bounded_file(path: &Path) -> Result<Vec<u8>, String> {
    let metadata = std::fs::metadata(path)
        .map_err(|err| format!("Failed to inspect copied image file: {err}"))?;
    if !metadata.is_file() {
        return Err("Copied image path is not a regular file.".to_string());
    }
    if metadata.len() > MAX_EXTERNAL_IMAGE_BYTES as u64 {
        return Err("Image exceeds the 64 MiB maximum file size.".to_string());
    }
    std::fs::read(path).map_err(|err| format!("Failed to read copied image file: {err}"))
}

pub(crate) fn report_file_error(app: &mut PaperCraftApp, message: String) -> bool {
    app.view.image_insert_error = Some(message.clone());
    app.session.last_export_status = Some(message);
    false
}

/// Attempts to insert an image represented by clipboard text.
///
/// Returns `None` for ordinary text, or `Some(inserted)` after handling SVG markup,
/// image data URLs, and local image paths / `file://` URIs.
pub(crate) fn try_insert_from_text(app: &mut PaperCraftApp, text: &str) -> Option<bool> {
    if let Some(bytes) = svg_bytes_from_text(text) {
        return Some(app.insert_image_from_bytes(bytes));
    }

    let trimmed = trim_surrounding_quotes(text);
    if trimmed.starts_with("data:image/") {
        return Some(match image_bytes_from_data_url(trimmed) {
            Some(bytes) => app.insert_image_from_bytes(&bytes),
            None => report_file_error(
                app,
                "The copied image data URL is invalid or exceeds 64 MiB.".to_string(),
            ),
        });
    }

    for line in text.lines().take(32) {
        let Some(path) = local_image_path_from_text(line) else {
            continue;
        };
        return Some(match read_bounded_file(&path) {
            Ok(bytes) => app.insert_image_from_bytes(&bytes),
            Err(message) => report_file_error(app, message),
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_svg_markup_without_accepting_lookalike_text() {
        let svg = svg_bytes_from_text("<?xml version=\"1.0\"?>\n<svg viewBox=\"0 0 4 2\"></svg>")
            .unwrap();
        assert_eq!(svg, b"<svg viewBox=\"0 0 4 2\"></svg>");
        assert_eq!(
            svg_bytes_from_text("<svg viewBox=\"0 0 1 1\"/>"),
            Some(b"<svg viewBox=\"0 0 1 1\"/>".as_slice())
        );
        assert!(svg_bytes_from_text("Discuss <svgroot> markup").is_none());
        assert!(svg_bytes_from_text("plain text").is_none());
    }

    #[test]
    fn decodes_data_urls_and_rejects_invalid_base64() {
        let encoded = papercraft_doc::base64_encode_bytes(b"image bytes");
        let data_url = format!("data:image/png;base64,{encoded}");
        assert_eq!(
            image_bytes_from_data_url(&data_url),
            Some(b"image bytes".to_vec())
        );
        assert_eq!(
            image_bytes_from_data_url("data:image/svg+xml,%3Csvg%3E%3C%2Fsvg%3E"),
            Some(b"<svg></svg>".to_vec())
        );
        assert!(image_bytes_from_data_url("data:image/png;base64,%%%").is_none());
    }
}
