//! Packed binary asset archive (`*.gfpack`) for release builds.
//!
//! Stores content-hashed blobs indexed by canonical relative path and
//! [`AssetId`](gf_core::ids::AssetId) (docs/architecture.md 11.4).

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gf_core::ids::AssetId;
use serde::{Deserialize, Serialize};

use crate::error::AssetError;
use crate::loader::FileSource;

/// Current binary format version for `*.gfpack` archives.
pub const ARCHIVE_FORMAT_VERSION: u32 = 1;

/// Magic bytes at the start of a `*.gfpack` archive.
const MAGIC: &[u8; 8] = b"GFARCH01";

/// Metadata for a single asset blob inside an archive.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveEntry {
    /// Normalized forward-slash relative path (e.g. `materials/stone.glyphmat.ron`).
    pub path: String,
    /// Stable asset identifier.
    pub id: AssetId,
    /// Byte offset from the start of the blob region.
    pub offset: u64,
    /// Byte length of the blob.
    pub length: u64,
    /// Asset kind / extension tag (e.g. `glyphmat.ron`, `png`).
    pub kind: String,
    /// Asset format version (1 if unversioned binary like PNG).
    pub version: u32,
    /// 64-bit FNV-1a content hash of the blob bytes.
    pub hash: u64,
}

/// Archive table of contents.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveToc {
    /// Archive format version (`ARCHIVE_FORMAT_VERSION`).
    pub version: u32,
    /// Entries sorted deterministically by normalized path.
    pub entries: Vec<ArchiveEntry>,
}

/// Builds a `*.gfpack` archive in deterministic path order.
#[derive(Clone, Debug, Default)]
pub struct ArchiveWriter {
    blobs: BTreeMap<String, PendingBlob>,
}

#[derive(Clone, Debug)]
struct PendingBlob {
    id: AssetId,
    kind: String,
    version: u32,
    data: Vec<u8>,
}

impl ArchiveWriter {
    /// Creates an empty archive writer.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds or replaces a blob at `relative_path`.
    ///
    /// The id of the blob is the id of its path
    /// ([`AssetId::from_path`]), which is the id the asset server gives
    /// the same file when it loads it: the two agree, so the index of the
    /// archive answers the question a handle asks (docs/architecture.md
    /// 11.1, 11.4).
    pub fn add_blob(
        &mut self,
        relative_path: impl Into<String>,
        kind: impl Into<String>,
        version: u32,
        data: Vec<u8>,
    ) {
        let normalized = normalize_path(&relative_path.into());
        self.blobs.insert(
            normalized.clone(),
            PendingBlob {
                id: AssetId::from_path(&normalized),
                kind: kind.into(),
                version,
                data,
            },
        );
    }

    /// Returns the number of queued blobs.
    #[must_use]
    pub fn len(&self) -> usize {
        self.blobs.len()
    }

    /// Returns `true` if no blobs have been added.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.blobs.is_empty()
    }

    /// Serializes the archive (`MAGIC || version || toc_len || toc || blobs`) into `w`.
    ///
    /// # Errors
    ///
    /// Returns [`AssetError::Io`] or [`AssetError::Parse`] if encoding or writing fails.
    pub fn write_to<W: Write>(&self, mut w: W) -> Result<ArchiveToc, AssetError> {
        let mut entries = Vec::with_capacity(self.blobs.len());
        let mut offset = 0_u64;
        for (path, blob) in &self.blobs {
            let length = u64::try_from(blob.data.len()).unwrap_or(u64::MAX);
            entries.push(ArchiveEntry {
                path: path.clone(),
                id: blob.id,
                offset,
                length,
                kind: blob.kind.clone(),
                version: blob.version,
                hash: fnv1a_64(&blob.data),
            });
            offset = offset.saturating_add(length);
        }

        let toc = ArchiveToc {
            version: ARCHIVE_FORMAT_VERSION,
            entries,
        };
        let toc_bytes = postcard::to_allocvec(&toc).map_err(|error| AssetError::Parse {
            path: Path::new("archive.gfpack").to_path_buf(),
            message: format!("failed to encode archive TOC: {error}"),
        })?;
        let toc_len = u32::try_from(toc_bytes.len()).unwrap_or(u32::MAX);

        let map_io = |error: std::io::Error| AssetError::Io {
            path: PathBuf::from("archive.gfpack"),
            message: error.to_string(),
        };

        w.write_all(MAGIC).map_err(map_io)?;
        w.write_all(&ARCHIVE_FORMAT_VERSION.to_le_bytes())
            .map_err(map_io)?;
        w.write_all(&toc_len.to_le_bytes()).map_err(map_io)?;
        w.write_all(&toc_bytes).map_err(map_io)?;
        for blob in self.blobs.values() {
            w.write_all(&blob.data).map_err(map_io)?;
        }
        Ok(toc)
    }
}

/// Reads blobs from an in-memory `*.gfpack` archive.
#[derive(Clone, Debug)]
pub struct ArchiveReader {
    toc: ArchiveToc,
    by_path: BTreeMap<String, usize>,
    by_id: BTreeMap<AssetId, usize>,
    blob_data: Vec<u8>,
}

impl ArchiveReader {
    /// Opens an archive from any reader.
    ///
    /// # Errors
    ///
    /// Returns [`AssetError`] if reading or validation fails.
    pub fn open<R: Read>(mut r: R) -> Result<Self, AssetError> {
        let mut bytes = Vec::new();
        r.read_to_end(&mut bytes).map_err(|error| AssetError::Io {
            path: PathBuf::from("archive.gfpack"),
            message: error.to_string(),
        })?;
        Self::from_bytes(&bytes)
    }

    /// Parses and validates an archive from raw bytes.
    ///
    /// # Errors
    ///
    /// Returns [`AssetError`] if the magic, version, or TOC is invalid.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, AssetError> {
        let parse_err = |msg: &str| AssetError::Parse {
            path: Path::new("archive.gfpack").to_path_buf(),
            message: msg.to_string(),
        };

        let magic = bytes.get(..8).ok_or_else(|| parse_err("truncated magic"))?;
        if magic != MAGIC {
            return Err(parse_err("invalid archive magic"));
        }

        let ver_bytes: [u8; 4] = bytes
            .get(8..12)
            .and_then(|s| s.try_into().ok())
            .ok_or_else(|| parse_err("truncated version"))?;
        let version = u32::from_le_bytes(ver_bytes);
        if version > ARCHIVE_FORMAT_VERSION {
            return Err(AssetError::Version {
                path: PathBuf::from("archive.gfpack"),
                found: version,
                known: ARCHIVE_FORMAT_VERSION,
            });
        }

        let toc_len_bytes: [u8; 4] = bytes
            .get(12..16)
            .and_then(|s| s.try_into().ok())
            .ok_or_else(|| parse_err("truncated TOC length"))?;
        let toc_len = u32::from_le_bytes(toc_len_bytes) as usize;
        let toc_end = 16_usize
            .checked_add(toc_len)
            .ok_or_else(|| parse_err("TOC length overflow"))?;
        let toc_bytes = bytes
            .get(16..toc_end)
            .ok_or_else(|| parse_err("truncated TOC"))?;

        let toc: ArchiveToc = postcard::from_bytes(toc_bytes)
            .map_err(|error| parse_err(&format!("invalid TOC: {error}")))?;
        let blob_data = bytes
            .get(toc_end..)
            .ok_or_else(|| parse_err("truncated blob region"))?
            .to_vec();

        let mut by_path = BTreeMap::new();
        let mut by_id = BTreeMap::new();
        for (idx, entry) in toc.entries.iter().enumerate() {
            by_path.insert(entry.path.clone(), idx);
            if entry.id != AssetId::default() {
                by_id.insert(entry.id, idx);
            }
        }

        Ok(Self {
            toc,
            by_path,
            by_id,
            blob_data,
        })
    }

    /// Returns all entries in the archive table of contents.
    #[must_use]
    pub fn entries(&self) -> &[ArchiveEntry] {
        &self.toc.entries
    }

    /// Reads and checksum-verifies a blob by normalized relative path.
    ///
    /// # Errors
    ///
    /// Returns [`AssetError`] if missing, out-of-bounds, or corrupted.
    pub fn read_by_path(&self, relative_path: &str) -> Result<&[u8], AssetError> {
        let normalized = normalize_path(relative_path);
        let idx = *self
            .by_path
            .get(&normalized)
            .ok_or_else(|| AssetError::Io {
                path: PathBuf::from(&normalized),
                message: "not found in archive".to_string(),
            })?;
        self.slice_entry(idx)
    }

    /// Reads and checksum-verifies a blob by [`AssetId`].
    ///
    /// # Errors
    ///
    /// Returns [`AssetError`] if missing, out-of-bounds, or corrupted.
    pub fn read_by_id(&self, id: AssetId) -> Result<&[u8], AssetError> {
        let idx = *self.by_id.get(&id).ok_or_else(|| AssetError::Io {
            path: PathBuf::from(id.to_string()),
            message: "asset id not found in archive".to_string(),
        })?;
        self.slice_entry(idx)
    }

    fn slice_entry(&self, idx: usize) -> Result<&[u8], AssetError> {
        let entry = &self.toc.entries[idx];
        let start = usize::try_from(entry.offset).map_err(|_| AssetError::Parse {
            path: Path::new(&entry.path).to_path_buf(),
            message: "offset overflow".to_string(),
        })?;
        let len = usize::try_from(entry.length).map_err(|_| AssetError::Parse {
            path: Path::new(&entry.path).to_path_buf(),
            message: "length overflow".to_string(),
        })?;
        let end = start.checked_add(len).ok_or_else(|| AssetError::Parse {
            path: Path::new(&entry.path).to_path_buf(),
            message: "range overflow".to_string(),
        })?;
        let slice = self
            .blob_data
            .get(start..end)
            .ok_or_else(|| AssetError::Parse {
                path: Path::new(&entry.path).to_path_buf(),
                message: "blob out of archive bounds".to_string(),
            })?;
        if fnv1a_64(slice) != entry.hash {
            return Err(AssetError::Parse {
                path: Path::new(&entry.path).to_path_buf(),
                message: "archive blob checksum mismatch".to_string(),
            });
        }
        Ok(slice)
    }
}

/// [`FileSource`] backed by a packed [`ArchiveReader`].
#[derive(Clone, Debug)]
pub struct ArchiveFileSource {
    archive: Arc<ArchiveReader>,
    strict: bool,
}

impl ArchiveFileSource {
    /// Creates a new [`ArchiveFileSource`] wrapping `archive`.
    #[must_use]
    pub fn new(archive: Arc<ArchiveReader>, strict: bool) -> Self {
        Self { archive, strict }
    }
}

impl FileSource for ArchiveFileSource {
    fn read(&self, path: &Path) -> Result<Vec<u8>, AssetError> {
        let key = path.to_string_lossy();
        self.archive.read_by_path(&key).map(<[u8]>::to_vec)
    }

    fn is_strict(&self) -> bool {
        self.strict
    }
}

fn normalize_path(raw: &str) -> String {
    raw.replace('\\', "/").trim_start_matches("./").to_string()
}

/// Deterministic 64-bit FNV-1a hash.
#[must_use]
pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0100_0000_01b3;
    let mut hash = OFFSET_BASIS;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(PRIME);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_round_trips_and_verifies_hashes() {
        let mut writer = ArchiveWriter::new();
        let id = AssetId::from_path("materials/stone.glyphmat.ron");
        writer.add_blob(
            "materials/stone.glyphmat.ron",
            "glyphmat.ron",
            2,
            b"(version: 2)".to_vec(),
        );
        writer.add_blob("textures/hero.png", "png", 1, vec![1, 2, 3, 4]);

        let mut buf = Vec::new();
        let toc = writer.write_to(&mut buf).expect("write");
        assert_eq!(toc.entries.len(), 2);

        let reader = ArchiveReader::open(buf.as_slice()).expect("open");
        assert_eq!(
            reader
                .read_by_path("materials/stone.glyphmat.ron")
                .expect("read by path"),
            b"(version: 2)"
        );
        assert_eq!(reader.read_by_id(id).expect("read by id"), b"(version: 2)");

        let source = ArchiveFileSource::new(Arc::new(reader), true);
        assert_eq!(
            source
                .read(Path::new("textures/hero.png"))
                .expect("file source"),
            vec![1, 2, 3, 4]
        );
    }

    #[test]
    fn detects_corrupted_blob() {
        let mut writer = ArchiveWriter::new();
        writer.add_blob("a.txt", "txt", 1, b"hello".to_vec());
        let mut buf = Vec::new();
        writer.write_to(&mut buf).expect("write");

        let last = buf.len() - 1;
        buf[last] ^= 0x01;
        let reader = ArchiveReader::from_bytes(&buf).expect("open");
        assert!(reader.read_by_path("a.txt").is_err());
    }
}
