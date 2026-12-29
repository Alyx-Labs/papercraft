//! `.pcraftpkg` complete workspace package archive (active notebooks, trash, and preferences).

use std::io::{Read, Write};

use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use papercraft_doc::{Document, UserStudioConfig};

use crate::{FormatError, binary};

pub const PACKAGE_MAGIC: &[u8; 4] = b"PCPK";
pub const LEGACY_PACKAGE_MAGIC: &[u8; 4] = b"NCPK";
pub const PACKAGE_VERSION: u16 = 1;
const PACKAGE_HEADER_LEN: usize = 8;

const MIN_DECOMPRESSED_BYTES_CAP: usize = 128 * 1024 * 1024;
const MAX_DECOMPRESSED_BYTES_CAP: usize = 512 * 1024 * 1024;
const MAX_DECOMPRESSION_RATIO: usize = 64;

pub const MAX_PACKAGE_NOTEBOOKS: usize = 1024;
pub const MAX_PACKAGE_TRASHED: usize = 1024;
const MAX_SOURCE_NAME_BYTES: usize = 1024;
const MAX_PREFS_JSON_BYTES: usize = 16 * 1024 * 1024;
const MAX_PACKAGE_ITEM_BYTES: usize = 128 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct PackagedTrashEntry {
    pub deleted_at_ms: i64,
    pub document: Document,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorkspacePackage {
    pub exported_at_ms: i64,
    pub source_name: String,
    pub prefs: UserStudioConfig,
    pub notebooks: Vec<Document>,
    pub trashed_notebooks: Vec<PackagedTrashEntry>,
}

/// Returns true when `bytes` begins with the `.pcraftpkg` (or legacy `.ncraftpkg`) magic header.
#[must_use]
pub fn looks_like_package_bytes(bytes: &[u8]) -> bool {
    bytes.len() >= PACKAGE_HEADER_LEN
        && (&bytes[..4] == PACKAGE_MAGIC || &bytes[..4] == LEGACY_PACKAGE_MAGIC)
}

fn check_package_raw_size(raw_len: usize) -> Result<(), FormatError> {
    if raw_len > MAX_DECOMPRESSED_BYTES_CAP {
        return Err(FormatError::PayloadTooLarge {
            limit_bytes: MAX_DECOMPRESSED_BYTES_CAP,
        });
    }
    Ok(())
}

struct BoundedPackageWriter<W: Write> {
    inner: W,
    written: usize,
}

impl<W: Write> BoundedPackageWriter<W> {
    const fn new(inner: W) -> Self {
        Self { inner, written: 0 }
    }

    fn into_inner(self) -> W {
        self.inner
    }
}

impl<W: Write> Write for BoundedPackageWriter<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let next = self.written.checked_add(buf.len()).ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, "package size overflow")
        })?;
        if check_package_raw_size(next).is_err() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("package payload exceeds {MAX_DECOMPRESSED_BYTES_CAP} bytes"),
            ));
        }
        let n = self.inner.write(buf)?;
        self.written = self.written.saturating_add(n);
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

fn map_package_write_err(err: std::io::Error) -> FormatError {
    if err.kind() == std::io::ErrorKind::InvalidData {
        FormatError::PayloadTooLarge {
            limit_bytes: MAX_DECOMPRESSED_BYTES_CAP,
        }
    } else {
        FormatError::Compression(err.to_string())
    }
}

/// Serializes an entire workspace (active notebooks, trash entries, and studio config)
/// into compressed `.pcraftpkg` v1 binary format.
pub fn save_package_bytes(pkg: &WorkspacePackage) -> Result<Vec<u8>, FormatError> {
    if pkg.notebooks.len() > MAX_PACKAGE_NOTEBOOKS {
        return Err(FormatError::PayloadTooLarge {
            limit_bytes: MAX_PACKAGE_NOTEBOOKS,
        });
    }
    if pkg.trashed_notebooks.len() > MAX_PACKAGE_TRASHED {
        return Err(FormatError::PayloadTooLarge {
            limit_bytes: MAX_PACKAGE_TRASHED,
        });
    }

    let mut out = Vec::with_capacity(PACKAGE_HEADER_LEN + 4096);
    out.extend_from_slice(PACKAGE_MAGIC);
    out.extend_from_slice(&PACKAGE_VERSION.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());

    let encoder = ZlibEncoder::new(out, Compression::fast());
    let mut writer = BoundedPackageWriter::new(encoder);

    writer
        .write_all(&pkg.exported_at_ms.to_le_bytes())
        .map_err(map_package_write_err)?;

    let clean_source: String = pkg
        .source_name
        .trim()
        .chars()
        .filter(|ch| !ch.is_control())
        .take(256)
        .collect();
    write_len_bytes_to(&mut writer, clean_source.as_bytes(), MAX_SOURCE_NAME_BYTES)?;

    let prefs_json = serde_json::to_vec(&pkg.prefs)?;
    write_len_bytes_to(&mut writer, &prefs_json, MAX_PREFS_JSON_BYTES)?;

    write_u32_to(&mut writer, pkg.notebooks.len())?;
    for doc in &pkg.notebooks {
        let doc_bytes = binary::encode_binary_v2(doc)?;
        write_len_bytes_to(&mut writer, &doc_bytes, MAX_PACKAGE_ITEM_BYTES)?;
    }

    write_u32_to(&mut writer, pkg.trashed_notebooks.len())?;
    for entry in &pkg.trashed_notebooks {
        writer
            .write_all(&entry.deleted_at_ms.to_le_bytes())
            .map_err(map_package_write_err)?;
        let doc_bytes = binary::encode_binary_v2(&entry.document)?;
        write_len_bytes_to(&mut writer, &doc_bytes, MAX_PACKAGE_ITEM_BYTES)?;
    }

    let bytes = writer
        .into_inner()
        .finish()
        .map_err(|e| FormatError::Compression(e.to_string()))?;
    if bytes.len() < PACKAGE_HEADER_LEN {
        return Err(FormatError::Compression(
            "package encoder produced empty output".to_string(),
        ));
    }
    Ok(bytes)
}

/// Decodes and validates a `.pcraftpkg` (or legacy `.ncraftpkg`) v1 workspace archive.
pub fn load_package_bytes(bytes: &[u8]) -> Result<WorkspacePackage, FormatError> {
    if crate::looks_like_encrypted_sync_bytes(bytes) {
        return Err(FormatError::EncryptedSyncedFile);
    }
    if bytes.len() < PACKAGE_HEADER_LEN {
        return Err(FormatError::BinaryCorrupt(
            "package file truncated before header".to_string(),
        ));
    }
    if &bytes[..4] != PACKAGE_MAGIC && &bytes[..4] != LEGACY_PACKAGE_MAGIC {
        return Err(FormatError::InvalidFormat(
            "missing .pcraftpkg magic header".to_string(),
        ));
    }
    let version = u16::from_le_bytes([bytes[4], bytes[5]]);
    if version != PACKAGE_VERSION {
        return Err(FormatError::UnsupportedVersion(u32::from(version)));
    }
    let flags = u16::from_le_bytes([bytes[6], bytes[7]]);
    if flags != 0 {
        return Err(FormatError::UnsupportedVersion(u32::from(flags)));
    }

    let payload = decompress_bounded(&bytes[PACKAGE_HEADER_LEN..])?;
    let mut reader = SliceReader {
        data: &payload,
        pos: 0,
    };

    let exported_at_ms = reader.read_i64()?;
    let source_bytes = reader.read_len_bytes(MAX_SOURCE_NAME_BYTES)?;
    let source_name = String::from_utf8(source_bytes.to_vec())
        .map_err(|_| FormatError::BinaryCorrupt("invalid UTF-8 package source name".to_string()))?;

    let prefs_bytes = reader.read_len_bytes(MAX_PREFS_JSON_BYTES)?;
    let mut prefs: UserStudioConfig = serde_json::from_slice(prefs_bytes)?;
    prefs.ui_scale = UserStudioConfig::sanitize_ui_scale(prefs.ui_scale);
    prefs.infinite_theme = prefs.infinite_theme.sanitized();

    let nb_count = reader.read_count(MAX_PACKAGE_NOTEBOOKS, "notebooks")?;
    let mut notebooks = Vec::with_capacity(nb_count.min(256));
    for _ in 0..nb_count {
        let item_bytes = reader.read_len_bytes(MAX_PACKAGE_ITEM_BYTES)?;
        notebooks.push(crate::load_document_bytes(item_bytes)?);
    }

    let trash_count = reader.read_count(MAX_PACKAGE_TRASHED, "trashed notebooks")?;
    let mut trashed_notebooks = Vec::with_capacity(trash_count.min(256));
    for _ in 0..trash_count {
        let deleted_at_ms = reader.read_i64()?;
        let item_bytes = reader.read_len_bytes(MAX_PACKAGE_ITEM_BYTES)?;
        trashed_notebooks.push(PackagedTrashEntry {
            deleted_at_ms,
            document: crate::load_document_bytes(item_bytes)?,
        });
    }

    if reader.remaining() != 0 {
        return Err(FormatError::BinaryCorrupt(
            "unexpected trailing bytes in package payload".to_string(),
        ));
    }

    Ok(WorkspacePackage {
        exported_at_ms,
        source_name,
        prefs,
        notebooks,
        trashed_notebooks,
    })
}

fn write_u32_to(out: &mut impl Write, len: usize) -> Result<(), FormatError> {
    let n = u32::try_from(len).map_err(|_| FormatError::PayloadTooLarge {
        limit_bytes: u32::MAX as usize,
    })?;
    out.write_all(&n.to_le_bytes())
        .map_err(map_package_write_err)
}

fn write_len_bytes_to(out: &mut impl Write, bytes: &[u8], limit: usize) -> Result<(), FormatError> {
    if bytes.len() > limit {
        return Err(FormatError::PayloadTooLarge { limit_bytes: limit });
    }
    write_u32_to(out, bytes.len())?;
    out.write_all(bytes).map_err(map_package_write_err)
}

fn decompress_bounded(compressed: &[u8]) -> Result<Vec<u8>, FormatError> {
    let cap = compressed
        .len()
        .saturating_mul(MAX_DECOMPRESSION_RATIO)
        .clamp(MIN_DECOMPRESSED_BYTES_CAP, MAX_DECOMPRESSED_BYTES_CAP);
    let decoder = ZlibDecoder::new(compressed);
    let mut limited = decoder.take((cap + 1) as u64);
    let mut raw = Vec::new();
    limited
        .read_to_end(&mut raw)
        .map_err(|e| FormatError::Compression(e.to_string()))?;
    if raw.len() > cap {
        return Err(FormatError::PayloadTooLarge { limit_bytes: cap });
    }
    Ok(raw)
}

struct SliceReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> SliceReader<'a> {
    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], FormatError> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| FormatError::BinaryCorrupt("integer overflow in reader".to_string()))?;
        let slice = self.data.get(self.pos..end).ok_or_else(|| {
            FormatError::BinaryCorrupt("unexpected EOF in package payload".to_string())
        })?;
        self.pos = end;
        Ok(slice)
    }

    fn read_u32(&mut self) -> Result<u32, FormatError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_i64(&mut self) -> Result<i64, FormatError> {
        let b = self.take(8)?;
        Ok(i64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn read_count(&mut self, max: usize, label: &str) -> Result<usize, FormatError> {
        let n = usize::try_from(self.read_u32()?)
            .map_err(|_| FormatError::PayloadTooLarge { limit_bytes: max })?;
        if n > max {
            return Err(FormatError::BinaryCorrupt(format!(
                "package {label} count {n} exceeds limit {max}"
            )));
        }
        Ok(n)
    }

    fn read_len_bytes(&mut self, max: usize) -> Result<&'a [u8], FormatError> {
        let len = self.read_count(max, "entry byte length")?;
        self.take(len)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use papercraft_doc::NotebookCover;

    #[test]
    fn package_round_trip_preserves_notebooks_trash_and_prefs() {
        let doc1 = Document {
            id: "nb-one".to_string(),
            title: "Math".to_string(),
            cover: NotebookCover::ClassicNavy,
            ..Default::default()
        };

        let doc2 = Document {
            id: "nb-two".to_string(),
            title: "Old Physics".to_string(),
            ..Default::default()
        };

        let mut prefs = UserStudioConfig::default();
        prefs.library_folders.push("School".to_string());
        prefs.ui_scale = 1.25;

        let pkg = WorkspacePackage {
            exported_at_ms: 1_700_000_123_456,
            source_name: "Bruno".to_string(),
            prefs: prefs.clone(),
            notebooks: vec![doc1.clone()],
            trashed_notebooks: vec![PackagedTrashEntry {
                deleted_at_ms: 1_700_000_000_000,
                document: doc2.clone(),
            }],
        };

        let encoded = save_package_bytes(&pkg).unwrap();
        assert!(looks_like_package_bytes(&encoded));
        let decoded = load_package_bytes(&encoded).unwrap();
        assert_eq!(decoded.exported_at_ms, pkg.exported_at_ms);
        assert_eq!(decoded.source_name, "Bruno");
        assert_eq!(decoded.prefs.library_folders, vec!["School".to_string()]);
        assert_eq!(decoded.notebooks.len(), 1);
        assert_eq!(decoded.notebooks[0].id, "nb-one");
        assert_eq!(decoded.notebooks[0].title, "Math");
        assert_eq!(decoded.trashed_notebooks.len(), 1);
        assert_eq!(
            decoded.trashed_notebooks[0].deleted_at_ms,
            1_700_000_000_000
        );
        assert_eq!(decoded.trashed_notebooks[0].document.id, "nb-two");
    }

    #[test]
    fn package_decoder_rejects_corrupt_and_unsupported_inputs() {
        assert!(!looks_like_package_bytes(b"PCFT\x02\x00\x00\x00"));
        assert!(matches!(
            load_package_bytes(b"short"),
            Err(FormatError::BinaryCorrupt(_))
        ));
        assert!(matches!(
            load_package_bytes(b"BAD!\x01\x00\x00\x00"),
            Err(FormatError::InvalidFormat(_))
        ));
        assert!(matches!(
            load_package_bytes(b"PCPK\x99\x00\x00\x00"),
            Err(FormatError::UnsupportedVersion(0x99))
        ));
        assert!(matches!(
            load_package_bytes(b"NCPK\x99\x00\x00\x00"),
            Err(FormatError::UnsupportedVersion(0x99))
        ));
    }

    #[test]
    fn package_raw_size_guard_matches_decoder_cap() {
        assert!(check_package_raw_size(MAX_DECOMPRESSED_BYTES_CAP).is_ok());
        assert!(matches!(
            check_package_raw_size(MAX_DECOMPRESSED_BYTES_CAP + 1),
            Err(FormatError::PayloadTooLarge {
                limit_bytes: MAX_DECOMPRESSED_BYTES_CAP
            })
        ));
    }

    #[test]
    fn package_streaming_round_trip_preserves_strokes_and_rejects_empty_and_oversized() {
        use papercraft_doc::{InkStroke, PenSettings, StrokeId, StrokeSample};

        assert!(matches!(
            load_package_bytes(b""),
            Err(FormatError::BinaryCorrupt(_))
        ));

        let mut doc_a = Document {
            id: "stream-a".to_string(),
            title: "Streaming Notes A".to_string(),
            cover: NotebookCover::SageGreen,
            ..Default::default()
        };
        let pts = vec![
            StrokeSample::from_xy_pressure(10.0, 20.0, 0.4),
            StrokeSample::from_xy_pressure(50.0, 90.0, 0.8),
        ];
        doc_a.strokes.push(std::sync::Arc::new(InkStroke::new(
            StrokeId(7),
            PenSettings::default(),
            pts.clone(),
            pts.clone(),
        )));
        doc_a.sync_active_to_pages();

        let mut doc_b = Document {
            id: "stream-b".to_string(),
            title: "Streaming Notes B".to_string(),
            ..Default::default()
        };
        doc_b.strokes.push(std::sync::Arc::new(InkStroke::new(
            StrokeId(8),
            PenSettings::default(),
            pts.clone(),
            pts,
        )));
        doc_b.sync_active_to_pages();

        let mut trashed = Document {
            id: "stream-trash".to_string(),
            title: "Old Draft".to_string(),
            ..Default::default()
        };
        trashed.sync_active_to_pages();

        let pkg = WorkspacePackage {
            exported_at_ms: 1_750_000_000_000,
            source_name: "Ana\nStudio".to_string(),
            prefs: UserStudioConfig::default(),
            notebooks: vec![doc_a, doc_b],
            trashed_notebooks: vec![PackagedTrashEntry {
                deleted_at_ms: 1_749_999_000_000,
                document: trashed,
            }],
        };

        let encoded = save_package_bytes(&pkg).unwrap();
        assert!(encoded.len() > PACKAGE_HEADER_LEN);
        assert!(looks_like_package_bytes(&encoded));
        let decoded = load_package_bytes(&encoded).unwrap();
        assert_eq!(decoded.source_name, "AnaStudio");
        assert_eq!(decoded.notebooks.len(), 2);
        assert_eq!(decoded.notebooks[0].strokes.len(), 1);
        assert_eq!(decoded.notebooks[1].title, "Streaming Notes B");
        assert_eq!(decoded.trashed_notebooks.len(), 1);
        assert_eq!(decoded.trashed_notebooks[0].document.id, "stream-trash");

        let mut writer = BoundedPackageWriter {
            inner: Vec::new(),
            written: MAX_DECOMPRESSED_BYTES_CAP - 4,
        };
        assert!(writer.write_all(b"1234").is_ok());
        let err = writer.write_all(b"5").unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
        assert!(matches!(
            map_package_write_err(err),
            FormatError::PayloadTooLarge {
                limit_bytes: MAX_DECOMPRESSED_BYTES_CAP
            }
        ));
    }
}
