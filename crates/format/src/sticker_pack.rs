//! `.pcraftstickers` portable sticker-library package with optional folder metadata.

use std::io::{Read, Write};

use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use papercraft_doc::{
    SavedElement, normalize_sticker_folders_and_elements, sanitize_saved_elements,
};

use crate::FormatError;

pub const STICKER_PACK_MAGIC: &[u8; 4] = b"PCST";
pub const STICKER_PACK_VERSION: u16 = 1;
const HEADER_LEN: usize = 8;
const MAX_SOURCE_NAME_BYTES: usize = 256;
const MAX_PACK_JSON_BYTES: usize = 128 * 1024 * 1024;
const MAX_DECOMPRESSED_BYTES: usize = 160 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct StickerPack {
    pub exported_at_ms: i64,
    pub source_name: String,
    pub elements: Vec<SavedElement>,
    /// Explicit sticker folders, including folders that do not currently contain stickers.
    pub folders: Vec<String>,
}

/// Returns true when `bytes` begins with the `.pcraftstickers` magic header.
#[must_use]
pub fn looks_like_sticker_pack_bytes(bytes: &[u8]) -> bool {
    bytes.len() >= HEADER_LEN && &bytes[..4] == STICKER_PACK_MAGIC
}

/// Serializes user stickers and their folder metadata into a compressed package.
pub fn save_sticker_pack_bytes(pack: &StickerPack) -> Result<Vec<u8>, FormatError> {
    let mut elements = sanitize_saved_elements(&pack.elements);
    if elements.is_empty() {
        return Err(FormatError::InvalidFormat(
            "sticker pack must contain at least one valid sticker".to_string(),
        ));
    }
    let source_name: String = pack
        .source_name
        .trim()
        .chars()
        .filter(|ch| !ch.is_control())
        .take(64)
        .collect();
    let folders = normalize_sticker_folders_and_elements(&pack.folders, &mut elements);
    let payload_json = serde_json::to_vec(&(&elements, &folders))?;
    let mut raw = Vec::with_capacity(payload_json.len().saturating_add(280));
    raw.extend_from_slice(&pack.exported_at_ms.max(0).to_le_bytes());
    write_len_bytes(&mut raw, source_name.as_bytes(), MAX_SOURCE_NAME_BYTES)?;
    write_len_bytes(&mut raw, &payload_json, MAX_PACK_JSON_BYTES)?;

    let mut out = Vec::with_capacity(HEADER_LEN + raw.len() / 2);
    out.extend_from_slice(STICKER_PACK_MAGIC);
    out.extend_from_slice(&STICKER_PACK_VERSION.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    let mut encoder = ZlibEncoder::new(out, Compression::fast());
    encoder
        .write_all(&raw)
        .map_err(|err| FormatError::Compression(err.to_string()))?;
    encoder
        .finish()
        .map_err(|err| FormatError::Compression(err.to_string()))
}

/// Decodes and sanitizes a `.pcraftstickers` package without touching the current workspace.
pub fn load_sticker_pack_bytes(bytes: &[u8]) -> Result<StickerPack, FormatError> {
    if crate::looks_like_encrypted_sync_bytes(bytes) {
        return Err(FormatError::EncryptedSyncedFile);
    }
    if bytes.len() < HEADER_LEN || !looks_like_sticker_pack_bytes(bytes) {
        return Err(FormatError::InvalidFormat(
            "missing .pcraftstickers magic header".to_string(),
        ));
    }
    let version = u16::from_le_bytes([bytes[4], bytes[5]]);
    if version != STICKER_PACK_VERSION {
        return Err(FormatError::UnsupportedVersion(u32::from(version)));
    }
    let flags = u16::from_le_bytes([bytes[6], bytes[7]]);
    if flags != 0 {
        return Err(FormatError::UnsupportedVersion(u32::from(flags)));
    }
    let payload = decompress_bounded(&bytes[HEADER_LEN..])?;
    let mut reader = PackReader {
        data: &payload,
        pos: 0,
    };
    let exported_at_ms = reader.read_i64()?;
    let source_name = String::from_utf8(reader.read_len_bytes(MAX_SOURCE_NAME_BYTES)?.to_vec())
        .map_err(|_| FormatError::BinaryCorrupt("invalid UTF-8 pack source name".to_string()))?;
    let payload_json = reader.read_len_bytes(MAX_PACK_JSON_BYTES)?;
    let (raw_elements, raw_folders): (Vec<SavedElement>, Vec<String>) =
        serde_json::from_slice(payload_json)?;
    if reader.remaining() != 0 {
        return Err(FormatError::BinaryCorrupt(
            "unexpected trailing bytes in sticker pack".to_string(),
        ));
    }
    let mut elements = sanitize_saved_elements(&raw_elements);
    if elements.is_empty() {
        return Err(FormatError::InvalidFormat(
            "sticker pack contains no valid stickers".to_string(),
        ));
    }
    let folders = normalize_sticker_folders_and_elements(&raw_folders, &mut elements);
    Ok(StickerPack {
        exported_at_ms,
        source_name,
        elements,
        folders,
    })
}

fn write_len_bytes(out: &mut Vec<u8>, bytes: &[u8], max: usize) -> Result<(), FormatError> {
    if bytes.len() > max {
        return Err(FormatError::PayloadTooLarge { limit_bytes: max });
    }
    let len = u32::try_from(bytes.len()).map_err(|_| FormatError::PayloadTooLarge {
        limit_bytes: u32::MAX as usize,
    })?;
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(bytes);
    Ok(())
}

struct PackReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl PackReader<'_> {
    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    fn read_exact(&mut self, len: usize) -> Result<&[u8], FormatError> {
        let end = self.pos.checked_add(len).ok_or_else(|| {
            FormatError::BinaryCorrupt("sticker pack offset overflow".to_string())
        })?;
        if end > self.data.len() {
            return Err(FormatError::BinaryCorrupt(
                "unexpected end of sticker pack".to_string(),
            ));
        }
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn read_i64(&mut self) -> Result<i64, FormatError> {
        let bytes: [u8; 8] = self.read_exact(8)?.try_into().map_err(|_| {
            FormatError::BinaryCorrupt("invalid sticker pack timestamp".to_string())
        })?;
        Ok(i64::from_le_bytes(bytes))
    }

    fn read_len_bytes(&mut self, max: usize) -> Result<&[u8], FormatError> {
        let len_bytes: [u8; 4] = self
            .read_exact(4)?
            .try_into()
            .map_err(|_| FormatError::BinaryCorrupt("invalid sticker pack length".to_string()))?;
        let len = u32::from_le_bytes(len_bytes) as usize;
        if len > max {
            return Err(FormatError::PayloadTooLarge { limit_bytes: max });
        }
        self.read_exact(len)
    }
}

fn decompress_bounded(bytes: &[u8]) -> Result<Vec<u8>, FormatError> {
    let mut decoder = ZlibDecoder::new(bytes);
    let mut out = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        let count = decoder
            .read(&mut buffer)
            .map_err(|err| FormatError::Compression(err.to_string()))?;
        if count == 0 {
            break;
        }
        if out.len().saturating_add(count) > MAX_DECOMPRESSED_BYTES {
            return Err(FormatError::PayloadTooLarge {
                limit_bytes: MAX_DECOMPRESSED_BYTES,
            });
        }
        out.extend_from_slice(&buffer[..count]);
    }
    let consumed = usize::try_from(decoder.total_in()).unwrap_or(usize::MAX);
    if consumed != bytes.len() {
        return Err(FormatError::BinaryCorrupt(
            "unexpected trailing bytes in compressed sticker pack".to_string(),
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use papercraft_doc::{PageImage, PenSettings, StrokeId, StrokeSample};

    fn sample_pack() -> StickerPack {
        let points = vec![
            StrokeSample::from_xy_pressure(1.0, 2.0, 0.5),
            StrokeSample::from_xy_pressure(4.0, 8.0, 0.8),
        ];
        StickerPack {
            exported_at_ms: 42,
            source_name: "Test User".to_string(),
            elements: vec![SavedElement {
                id: "el_test".to_string(),
                name: "Folder Sticker".to_string(),
                width: 64.0,
                height: 48.0,
                folder_path: Some("Shared/Icons".to_string()),
                images: vec![PageImage {
                    png_bytes: std::sync::Arc::new(vec![1, 2, 3]),
                    ..PageImage::default()
                }],
                strokes: vec![papercraft_doc::InkStroke::new(
                    StrokeId(1),
                    PenSettings::default(),
                    points.clone(),
                    points,
                )],
                ..SavedElement::default()
            }],
            folders: vec!["Shared".to_string(), "Shared/Icons".to_string()],
        }
    }

    #[test]
    fn sticker_pack_roundtrip_preserves_folder_metadata() {
        let bytes = save_sticker_pack_bytes(&sample_pack()).unwrap();
        assert!(looks_like_sticker_pack_bytes(&bytes));
        let decoded = load_sticker_pack_bytes(&bytes).unwrap();
        assert_eq!(decoded.source_name, "Test User");
        assert_eq!(decoded.elements.len(), 1);
        assert_eq!(decoded.folders.len(), 2);
        assert_eq!(decoded.folders[0], "Shared");
        assert_eq!(
            decoded.elements[0].folder_path.as_deref(),
            Some("Shared/Icons")
        );
        assert!(!decoded.elements[0].built_in);
    }

    #[test]
    fn sticker_pack_rejects_empty_and_trailing_payloads() {
        let empty = StickerPack {
            exported_at_ms: 0,
            source_name: String::new(),
            elements: Vec::new(),
            folders: Vec::new(),
        };
        assert!(save_sticker_pack_bytes(&empty).is_err());
        let mut bytes = save_sticker_pack_bytes(&sample_pack()).unwrap();
        bytes.push(0);
        assert!(load_sticker_pack_bytes(&bytes).is_err());
    }

    #[test]
    fn sticker_pack_reconstructs_missing_folder_entries_and_aligns_casing() {
        let mut pack = sample_pack();
        pack.folders = vec!["shared/icons".to_string()];
        let bytes = save_sticker_pack_bytes(&pack).unwrap();
        let decoded = load_sticker_pack_bytes(&bytes).unwrap();
        assert_eq!(
            decoded.folders,
            vec!["shared".to_string(), "shared/icons".to_string()]
        );
        assert_eq!(
            decoded.elements[0].folder_path.as_deref(),
            Some("shared/icons")
        );
    }

    #[test]
    fn sticker_pack_roundtrips_more_than_48_stickers_and_128_collections() {
        let points = vec![
            StrokeSample::from_xy_pressure(1.0, 2.0, 0.5),
            StrokeSample::from_xy_pressure(6.0, 9.0, 0.8),
        ];
        let elements: Vec<SavedElement> = (0..80)
            .map(|i| SavedElement {
                id: format!("el_{i}"),
                name: format!("Sticker {i}"),
                width: 32.0,
                height: 24.0,
                folder_path: Some(format!("Set {i}")),
                strokes: vec![papercraft_doc::InkStroke::new(
                    StrokeId(1),
                    PenSettings::default(),
                    points.clone(),
                    points.clone(),
                )],
                ..SavedElement::default()
            })
            .collect();
        let folders: Vec<String> = (0..140).map(|i| format!("Set {i}")).collect();
        let pack = StickerPack {
            exported_at_ms: 99,
            source_name: "Large Library".to_string(),
            elements,
            folders,
        };
        let bytes = save_sticker_pack_bytes(&pack).unwrap();
        let decoded = load_sticker_pack_bytes(&bytes).unwrap();
        assert_eq!(decoded.elements.len(), 80);
        assert_eq!(decoded.folders.len(), 140);
        assert_eq!(decoded.elements[79].folder_path.as_deref(), Some("Set 79"));
    }
}
