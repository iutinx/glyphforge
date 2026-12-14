//! Versioned binary snapshots for savegames and play-in-editor restore.
//!
//! Save files share the same container conventions as replays
//! (docs/architecture.md 6.6, 11.4): a magic header, format version,
//! engine/game versions, tick, seed, state hash, `postcard`-encoded
//! payload, and a trailing checksum.

use std::io::{Read, Write};
use std::path::Path;

use gf_core::time::Tick;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::hash::StateHash;

/// Current binary save-container format version.
pub const SAVE_FILE_VERSION: u32 = 1;

/// Magic bytes at the start of a save file.
const MAGIC: &[u8; 8] = b"GFSAVE01";

/// Errors produced when reading or writing a simulation snapshot.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum SnapshotError {
    /// I/O error reading or writing the snapshot stream or file.
    #[error("snapshot I/O error: {message}")]
    Io {
        /// Human-readable OS error.
        message: String,
    },

    /// The stream does not begin with the `GFSAVE01` magic header or is truncated.
    #[error("the data is not a valid glyphforge save")]
    NotASave,

    /// The file's format version is newer than this engine supports.
    #[error("save version {found} is newer than supported version {known}")]
    Version {
        /// Version found in the file.
        found: u32,
        /// Maximum supported version.
        known: u32,
    },

    /// The payload checksum does not match.
    #[error("the save file is corrupted (checksum mismatch)")]
    Checksum,

    /// Payload deserialization or serialization failed.
    #[error("snapshot payload error: {message}")]
    Payload {
        /// Underlying `postcard` error.
        message: String,
    },
}

/// Trait implemented by snapshot types that can be saved to and loaded from streams.
pub trait SimSnapshot: Sized {
    /// Serializes this snapshot to `w`.
    ///
    /// # Errors
    ///
    /// Returns an error if serialization or writing fails.
    fn save(&self, w: &mut dyn Write) -> Result<(), SnapshotError>;

    /// Deserializes a snapshot from `r`.
    ///
    /// # Errors
    ///
    /// Returns an error if reading, header/checksum validation, or decoding fails.
    fn load(r: &mut dyn Read) -> Result<Self, SnapshotError>;
}

/// Metadata stored in the header of a versioned save container.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveHeader {
    /// Container format version (`SAVE_FILE_VERSION`).
    pub version: u32,
    /// Engine version string.
    pub engine: String,
    /// Game version string.
    pub game: String,
    /// Simulation tick when the snapshot was captured.
    pub tick: Tick,
    /// Simulation seed of the run.
    pub seed: u64,
    /// Canonical state hash at `tick`.
    pub state_hash: StateHash,
}

/// A versioned, checksummed binary container wrapping a `postcard` payload.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveContainer<T> {
    /// Save metadata header.
    pub header: SaveHeader,
    /// Game/world payload.
    pub payload: T,
}

impl<T> SaveContainer<T>
where
    T: Serialize + for<'de> Deserialize<'de>,
{
    /// Creates a new save container stamped with [`SAVE_FILE_VERSION`].
    #[must_use]
    pub fn new(header: SaveHeader, payload: T) -> Self {
        let mut header = header;
        header.version = SAVE_FILE_VERSION;
        Self { header, payload }
    }

    /// Encodes the container to bytes (`MAGIC || version || header_len || header || payload_len || payload || checksum`).
    ///
    /// # Errors
    ///
    /// Returns [`SnapshotError::Payload`] if `postcard` serialization fails.
    pub fn to_bytes(&self) -> Result<Vec<u8>, SnapshotError> {
        let header_bytes =
            postcard::to_allocvec(&self.header).map_err(|error| SnapshotError::Payload {
                message: error.to_string(),
            })?;
        let payload_bytes =
            postcard::to_allocvec(&self.payload).map_err(|error| SnapshotError::Payload {
                message: error.to_string(),
            })?;

        let mut checksum = StateHash::new();
        checksum.write(&header_bytes);
        checksum.write(&payload_bytes);

        let mut out = Vec::with_capacity(16 + header_bytes.len() + payload_bytes.len() + 8);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&self.header.version.to_le_bytes());
        out.extend_from_slice(
            &u32::try_from(header_bytes.len())
                .unwrap_or(u32::MAX)
                .to_le_bytes(),
        );
        out.extend_from_slice(&header_bytes);
        out.extend_from_slice(
            &u32::try_from(payload_bytes.len())
                .unwrap_or(u32::MAX)
                .to_le_bytes(),
        );
        out.extend_from_slice(&payload_bytes);
        out.extend_from_slice(&checksum.as_u64().to_le_bytes());
        Ok(out)
    }

    /// Decodes a container from raw bytes, verifying magic, version, and checksum.
    ///
    /// # Errors
    ///
    /// Returns [`SnapshotError`] if the bytes are truncated, have an unknown version,
    /// fail checksum verification, or fail `postcard` decoding.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, SnapshotError> {
        let mut at = 0_usize;
        let magic = bytes.get(..8).ok_or(SnapshotError::NotASave)?;
        if magic != MAGIC {
            return Err(SnapshotError::NotASave);
        }
        at += 8;

        let version = read_u32(bytes, &mut at)?;
        if version > SAVE_FILE_VERSION {
            return Err(SnapshotError::Version {
                found: version,
                known: SAVE_FILE_VERSION,
            });
        }

        let header_len = read_u32(bytes, &mut at)? as usize;
        let header_end = at.checked_add(header_len).ok_or(SnapshotError::NotASave)?;
        let header_bytes = bytes.get(at..header_end).ok_or(SnapshotError::NotASave)?;
        at = header_end;

        let payload_len = read_u32(bytes, &mut at)? as usize;
        let payload_end = at.checked_add(payload_len).ok_or(SnapshotError::NotASave)?;
        let payload_bytes = bytes.get(at..payload_end).ok_or(SnapshotError::NotASave)?;
        at = payload_end;

        let checksum = read_u64(bytes, &mut at)?;
        let mut actual = StateHash::new();
        actual.write(header_bytes);
        actual.write(payload_bytes);
        if actual.as_u64() != checksum {
            return Err(SnapshotError::Checksum);
        }

        let header: SaveHeader =
            postcard::from_bytes(header_bytes).map_err(|error| SnapshotError::Payload {
                message: error.to_string(),
            })?;
        let payload: T =
            postcard::from_bytes(payload_bytes).map_err(|error| SnapshotError::Payload {
                message: error.to_string(),
            })?;

        Ok(Self { header, payload })
    }

    /// Writes the save container to a file.
    ///
    /// # Errors
    ///
    /// Returns [`SnapshotError::Io`] or [`SnapshotError::Payload`].
    pub fn write_file(&self, path: &Path) -> Result<(), SnapshotError> {
        let bytes = self.to_bytes()?;
        std::fs::write(path, bytes).map_err(|error| SnapshotError::Io {
            message: format!("{}: {error}", path.display()),
        })
    }

    /// Reads a save container from a file.
    ///
    /// # Errors
    ///
    /// Returns [`SnapshotError`] if reading or decoding fails.
    pub fn read_file(path: &Path) -> Result<Self, SnapshotError> {
        let bytes = std::fs::read(path).map_err(|error| SnapshotError::Io {
            message: format!("{}: {error}", path.display()),
        })?;
        Self::from_bytes(&bytes)
    }
}

impl<T> SimSnapshot for SaveContainer<T>
where
    T: Serialize + for<'de> Deserialize<'de>,
{
    fn save(&self, w: &mut dyn Write) -> Result<(), SnapshotError> {
        let bytes = self.to_bytes()?;
        w.write_all(&bytes).map_err(|error| SnapshotError::Io {
            message: error.to_string(),
        })
    }

    fn load(r: &mut dyn Read) -> Result<Self, SnapshotError> {
        let mut bytes = Vec::new();
        r.read_to_end(&mut bytes)
            .map_err(|error| SnapshotError::Io {
                message: error.to_string(),
            })?;
        Self::from_bytes(&bytes)
    }
}

fn read_u32(bytes: &[u8], at: &mut usize) -> Result<u32, SnapshotError> {
    let end = at.checked_add(4).ok_or(SnapshotError::NotASave)?;
    let slice = bytes.get(*at..end).ok_or(SnapshotError::NotASave)?;
    *at = end;
    let arr: [u8; 4] = slice.try_into().map_err(|_| SnapshotError::NotASave)?;
    Ok(u32::from_le_bytes(arr))
}

fn read_u64(bytes: &[u8], at: &mut usize) -> Result<u64, SnapshotError> {
    let end = at.checked_add(8).ok_or(SnapshotError::NotASave)?;
    let slice = bytes.get(*at..end).ok_or(SnapshotError::NotASave)?;
    *at = end;
    let arr: [u8; 8] = slice.try_into().map_err(|_| SnapshotError::NotASave)?;
    Ok(u64::from_le_bytes(arr))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    struct DummyState {
        hp: u32,
        gold: u32,
    }

    #[test]
    fn container_round_trips_through_stream() {
        let header = SaveHeader {
            version: SAVE_FILE_VERSION,
            engine: "0.1.0".to_string(),
            game: "0.1.0".to_string(),
            tick: Tick::new(42),
            seed: 99,
            state_hash: StateHash::new(),
        };
        let container = SaveContainer::new(header, DummyState { hp: 25, gold: 100 });

        let mut buf = Vec::new();
        container.save(&mut buf).expect("save");
        let loaded = SaveContainer::<DummyState>::load(&mut buf.as_slice()).expect("load");
        assert_eq!(container, loaded);
    }

    #[test]
    fn detects_corrupted_payload_and_bad_magic() {
        let container = SaveContainer::new(SaveHeader::default(), DummyState { hp: 10, gold: 5 });
        let mut bytes = container.to_bytes().expect("encode");
        let last_payload_idx = bytes.len() - 9;
        bytes[last_payload_idx] ^= 0xff;
        assert!(matches!(
            SaveContainer::<DummyState>::from_bytes(&bytes),
            Err(SnapshotError::Checksum)
        ));

        bytes[0] = b'X';
        assert!(matches!(
            SaveContainer::<DummyState>::from_bytes(&bytes),
            Err(SnapshotError::NotASave)
        ));
    }

    #[test]
    fn rejects_newer_save_version() {
        let container = SaveContainer::new(SaveHeader::default(), DummyState { hp: 1, gold: 2 });
        let mut bytes = container.to_bytes().expect("encode");
        let future = (SAVE_FILE_VERSION + 1).to_le_bytes();
        bytes[8..12].copy_from_slice(&future);
        assert!(matches!(
            SaveContainer::<DummyState>::from_bytes(&bytes),
            Err(SnapshotError::Version { .. })
        ));
    }
}
