//! The errors of the asset layer.
//!
//! The engine fails soft (docs/architecture.md 1.4): an asset that cannot be
//! read shows a placeholder and logs an error instead of crashing. These
//! errors are therefore values that the server turns into events, and
//! nothing here panics.

use std::path::PathBuf;

use thiserror::Error;

/// What can go wrong when an asset is loaded.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum AssetError {
    /// A file could not be read.
    #[error("cannot read {path}: {message}")]
    Io {
        /// The file that could not be read.
        path: PathBuf,
        /// What the file system said.
        message: String,
    },

    /// A file is not what it should be.
    #[error("cannot parse {path}: {message}")]
    Parse {
        /// The file that could not be parsed.
        path: PathBuf,
        /// What the parser said.
        message: String,
    },

    /// A file is of a version the engine does not know.
    #[error("{path} is version {found}, the engine knows version {known}")]
    Version {
        /// The file of the wrong version.
        path: PathBuf,
        /// The version in the file.
        found: u32,
        /// The version the engine understands.
        known: u32,
    },

    /// No loader reads the file.
    #[error("no loader for {path}")]
    NoLoader {
        /// The file nothing can read.
        path: PathBuf,
    },

    /// A loader gave an asset of another kind.
    #[error("the loader of {path} gave the wrong kind of asset")]
    WrongKind {
        /// The file of the wrong kind.
        path: PathBuf,
    },

    /// A file has fields the engine does not know.
    #[error("{path} has fields the engine does not know: {fields}")]
    UnknownFields {
        /// The file with the unknown fields.
        path: PathBuf,
        /// The fields, and where they are.
        fields: String,
    },
}

impl AssetError {
    /// The file the error is about.
    #[must_use]
    pub fn path(&self) -> &PathBuf {
        match self {
            Self::Io { path, .. }
            | Self::Parse { path, .. }
            | Self::Version { path, .. }
            | Self::NoLoader { path }
            | Self::WrongKind { path }
            | Self::UnknownFields { path, .. } => path,
        }
    }
}

impl From<AssetError> for gf_core::errors::Error {
    fn from(error: AssetError) -> Self {
        Self::Asset(error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_errors_name_the_file() {
        let error = AssetError::Io {
            path: PathBuf::from("assets/theme.ron"),
            message: "no such file".to_owned(),
        };
        assert_eq!(error.path(), &PathBuf::from("assets/theme.ron"));
        assert!(error.to_string().contains("assets/theme.ron"));
        assert!(error.to_string().contains("no such file"));
    }

    #[test]
    fn a_version_error_says_what_it_found_and_what_it_knows() {
        let error = AssetError::Version {
            path: PathBuf::from("atlas.ron"),
            found: 7,
            known: 1,
        };
        assert_eq!(
            error.to_string(),
            "atlas.ron is version 7, the engine knows version 1"
        );
    }

    #[test]
    fn the_errors_become_the_base_error_of_the_engine() {
        let error: gf_core::errors::Error = AssetError::NoLoader {
            path: PathBuf::from("thing.bin"),
        }
        .into();
        assert!(matches!(error, gf_core::errors::Error::Asset(_)));
    }
}
