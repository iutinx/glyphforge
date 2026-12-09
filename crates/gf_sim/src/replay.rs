//! The replay of a run of the simulation.
//!
//! A replay is the seed of the run, the versions of the engine and of
//! the game, and the input of every tick (docs/architecture.md 6.3). It
//! is what makes a run repeatable, and it is what a test compares
//! against (docs/architecture.md 15.4).
//!
//! The file has a header — the magic, the version of the format, the
//! versions of the engine and of the game — and a checksum of the
//! payload, so that a file that is not a replay is refused and a file
//! that is damaged is noticed (docs/architecture.md 11.4). The payload
//! itself is [postcard], which is small and exact: a replay of a long
//! run has to fit on disk without being read into memory twice.

use std::path::Path;

use gf_core::time::Tick;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::hash::StateHash;
use crate::input::SimInput;

/// The version of the format of the replay file.
pub const REPLAY_FILE_VERSION: u32 = 1;

/// The magic at the start of a replay file.
const MAGIC: &[u8; 8] = b"GFREPLAY";

/// What can go wrong when a replay is read or written.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum ReplayError {
    /// The file could not be read or written.
    #[error("cannot read {path}: {message}")]
    Io {
        /// The file that could not be read.
        path: String,
        /// What the file system said.
        message: String,
    },

    /// The file is not a replay.
    #[error("the file is not a replay")]
    NotAReplay,

    /// The file is of a version the engine does not know.
    #[error("the replay is version {found}, the engine knows version {known}")]
    Version {
        /// The version in the file.
        found: u32,
        /// The version the engine knows.
        known: u32,
    },

    /// The file is damaged.
    #[error("the replay is damaged: the checksum does not match")]
    Checksum,

    /// The payload of the file is not a replay.
    #[error("the replay cannot be read: {message}")]
    Payload {
        /// What the reader said.
        message: String,
    },
}

/// A replay of a run of the simulation.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Replay {
    /// The version of the format of the file.
    pub version: u32,
    /// The version of the engine that wrote it.
    pub engine: String,
    /// The version of the game that wrote it.
    pub game: String,
    /// The seed of the run.
    pub seed: u64,
    /// The input of every tick.
    pub inputs: Vec<SimInput>,
    /// The hash of the state at the ticks of the checkpoints.
    pub checkpoints: Vec<(Tick, StateHash)>,
}

impl Replay {
    /// A replay of a run with a seed.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self {
            version: REPLAY_FILE_VERSION,
            engine: String::new(),
            game: String::new(),
            seed,
            inputs: Vec::new(),
            checkpoints: Vec::new(),
        }
    }

    /// How many ticks the replay holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.inputs.len()
    }

    /// Whether the replay holds no ticks.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.inputs.is_empty()
    }

    /// The input of a tick.
    #[must_use]
    pub fn input_at(&self, tick: Tick) -> Option<&SimInput> {
        self.inputs.iter().find(|input| input.tick == tick)
    }

    /// Adds the input of a tick.
    pub fn push(&mut self, input: SimInput) {
        self.inputs.push(input);
    }

    /// The bytes of the replay file.
    ///
    /// # Errors
    ///
    /// Returns an error when the payload cannot be written.
    pub fn to_bytes(&self) -> Result<Vec<u8>, ReplayError> {
        let payload = postcard::to_allocvec(self).map_err(|error| ReplayError::Payload {
            message: error.to_string(),
        })?;

        let mut checksum = StateHash::new();
        checksum.write(&payload);

        let mut bytes = Vec::with_capacity(payload.len() + 32);
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&self.version.to_le_bytes());
        bytes.extend_from_slice(&string_bytes(&self.engine));
        bytes.extend_from_slice(&string_bytes(&self.game));
        bytes.extend_from_slice(
            &u32::try_from(payload.len())
                .unwrap_or(u32::MAX)
                .to_le_bytes(),
        );
        bytes.extend_from_slice(&payload);
        bytes.extend_from_slice(&checksum.as_u64().to_le_bytes());
        Ok(bytes)
    }

    /// Reads a replay from the bytes of a file.
    ///
    /// # Errors
    ///
    /// Returns an error when the file is not a replay, when it is of a
    /// version the engine does not know, when it is damaged, or when its
    /// payload is not a replay.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, ReplayError> {
        let mut at = 0_usize;
        let magic = bytes.get(..8).ok_or(ReplayError::NotAReplay)?;
        if magic != MAGIC {
            return Err(ReplayError::NotAReplay);
        }
        at += 8;

        let version = read_u32(bytes, &mut at)?;
        if version > REPLAY_FILE_VERSION {
            return Err(ReplayError::Version {
                found: version,
                known: REPLAY_FILE_VERSION,
            });
        }

        let engine = read_string(bytes, &mut at)?;
        let game = read_string(bytes, &mut at)?;

        let length = read_u32(bytes, &mut at)? as usize;
        let payload = bytes.get(at..at + length).ok_or(ReplayError::NotAReplay)?;
        at += length;

        let checksum = read_u64(bytes, &mut at)?;
        let mut hash = StateHash::new();
        hash.write(payload);
        if hash.as_u64() != checksum {
            return Err(ReplayError::Checksum);
        }

        let mut replay: Self =
            postcard::from_bytes(payload).map_err(|error| ReplayError::Payload {
                message: error.to_string(),
            })?;
        replay.version = version;
        replay.engine = engine;
        replay.game = game;
        Ok(replay)
    }

    /// Writes the replay to a file.
    ///
    /// # Errors
    ///
    /// Returns an error when the file cannot be written.
    pub fn write(&self, path: &Path) -> Result<(), ReplayError> {
        let bytes = self.to_bytes()?;
        std::fs::write(path, bytes).map_err(|error| ReplayError::Io {
            path: path.display().to_string(),
            message: error.to_string(),
        })
    }

    /// Reads a replay from a file.
    ///
    /// # Errors
    ///
    /// Returns an error when the file cannot be read, when it is not a
    /// replay, or when it is damaged.
    pub fn read(path: &Path) -> Result<Self, ReplayError> {
        let bytes = std::fs::read(path).map_err(|error| ReplayError::Io {
            path: path.display().to_string(),
            message: error.to_string(),
        })?;
        Self::from_bytes(&bytes)
    }
}

/// The bytes of a string: its length and the bytes of it.
fn string_bytes(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(text.len() + 2);
    bytes.extend_from_slice(&u16::try_from(text.len()).unwrap_or(u16::MAX).to_le_bytes());
    bytes.extend_from_slice(text.as_bytes());
    bytes
}

/// Reads a number of four bytes.
fn read_u32(bytes: &[u8], at: &mut usize) -> Result<u32, ReplayError> {
    let slice = bytes.get(*at..*at + 4).ok_or(ReplayError::NotAReplay)?;
    *at += 4;
    Ok(u32::from_le_bytes(slice.try_into().unwrap_or([0; 4])))
}

/// Reads a number of eight bytes.
fn read_u64(bytes: &[u8], at: &mut usize) -> Result<u64, ReplayError> {
    let slice = bytes.get(*at..*at + 8).ok_or(ReplayError::NotAReplay)?;
    *at += 8;
    Ok(u64::from_le_bytes(slice.try_into().unwrap_or([0; 8])))
}

/// Reads a string: its length and the bytes of it.
fn read_string(bytes: &[u8], at: &mut usize) -> Result<String, ReplayError> {
    let length = usize::from(read_u16(bytes, at)?);
    let slice = bytes
        .get(*at..*at + length)
        .ok_or(ReplayError::NotAReplay)?;
    *at += length;
    String::from_utf8(slice.to_vec()).map_err(|error| ReplayError::Payload {
        message: error.to_string(),
    })
}

/// Reads a number of two bytes.
fn read_u16(bytes: &[u8], at: &mut usize) -> Result<u16, ReplayError> {
    let slice = bytes.get(*at..*at + 2).ok_or(ReplayError::NotAReplay)?;
    *at += 2;
    Ok(u16::from_le_bytes(slice.try_into().unwrap_or([0; 2])))
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::input::{ActionFrame, SimCommand};

    /// A replay with a few ticks in it.
    fn sample() -> Replay {
        let mut replay = Replay::new(1234);
        replay.engine = "0.1.0".to_owned();
        replay.game = "sandbox".to_owned();
        for tick in 0..3 {
            replay.push(SimInput {
                tick: Tick::new(tick),
                actions: ActionFrame {
                    pressed: vec![1],
                    held: vec![1, 2],
                    released: vec![],
                    axes: vec![(3, -100)],
                },
                commands: vec![SimCommand::new("pause")],
            });
        }
        replay.checkpoints.push((Tick::new(2), StateHash::new()));
        replay
    }

    #[test]
    fn a_replay_survives_the_round_trip() {
        let replay = sample();
        let bytes = replay.to_bytes().expect("the replay is written");
        let read = Replay::from_bytes(&bytes).expect("the replay is read");

        assert_eq!(read, replay);
        assert_eq!(read.len(), 3);
        assert_eq!(read.seed, 1234);
        assert_eq!(read.engine, "0.1.0");
        assert_eq!(read.game, "sandbox");
    }

    #[test]
    fn the_input_of_a_tick_is_found() {
        let replay = sample();
        let input = replay.input_at(Tick::new(1)).expect("the tick is there");
        assert!(input.actions.is_pressed(1));
        assert!(replay.input_at(Tick::new(9)).is_none());
    }

    #[test]
    fn a_file_that_is_not_a_replay_is_refused() {
        let error = Replay::from_bytes(b"not a replay at all").expect_err("it is not one");
        assert!(matches!(error, ReplayError::NotAReplay));
    }

    #[test]
    fn a_damaged_replay_is_refused() {
        let mut bytes = sample().to_bytes().expect("the replay is written");
        let last = bytes.len() - 1;
        bytes[last] = bytes[last].wrapping_add(1);

        let error = Replay::from_bytes(&bytes).expect_err("it is damaged");
        assert!(matches!(error, ReplayError::Checksum));
    }

    #[test]
    fn a_replay_of_a_newer_version_is_refused() {
        let mut replay = sample();
        replay.version = REPLAY_FILE_VERSION + 1;
        let bytes = replay.to_bytes().expect("the replay is written");

        let error = Replay::from_bytes(&bytes).expect_err("the version is too new");
        assert!(matches!(error, ReplayError::Version { .. }));
    }

    #[test]
    fn a_replay_that_is_cut_short_is_refused() {
        let bytes = sample().to_bytes().expect("the replay is written");
        let error = Replay::from_bytes(&bytes[..bytes.len() - 4]).expect_err("it is short");
        assert!(matches!(
            error,
            ReplayError::NotAReplay | ReplayError::Checksum | ReplayError::Payload { .. }
        ));
    }

    #[test]
    fn a_replay_is_written_to_a_file_and_read_back() {
        let directory = std::env::temp_dir().join(format!("gf_sim_replay_{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("the directory is made");
        let path = directory.join("run.replay");

        let replay = sample();
        replay.write(&path).expect("the replay is written");
        let read = Replay::read(&path).expect("the replay is read");
        assert_eq!(read, replay);

        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn the_version_of_the_format_is_one() {
        assert_eq!(REPLAY_FILE_VERSION, 1);
    }
}
