//! Error types shared across the engine.
//!
//! The engine fails soft (docs/architecture.md 1.4): a bad asset or shader
//! shows a placeholder and logs an error instead of crashing. Errors are
//! therefore ordinary values, and nothing in this crate panics on bad input.
//! Crates that need more detail add their own variants and convert into
//! [`Error`].

use thiserror::Error;

/// The engine's base error type.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum Error {
    /// An I/O operation failed.
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),

    /// A value was not acceptable.
    #[error("invalid value: {0}")]
    Invalid(String),

    /// Something required could not be found.
    #[error("not found: {0}")]
    NotFound(String),

    /// An asset could not be loaded, parsed or migrated.
    #[error("asset error: {0}")]
    Asset(String),
}

/// Result alias using the engine's base error type.
pub type Result<T, E = Error> = core::result::Result<T, E>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn io_errors_convert_into_the_base_error() {
        let io = std::io::Error::new(std::io::ErrorKind::NotFound, "missing file");
        let error: Error = io.into();
        assert!(matches!(error, Error::Io(_)));
        assert!(error.to_string().starts_with("i/o error:"));
    }

    #[test]
    fn messages_name_the_problem() {
        assert_eq!(
            Error::Invalid("negative radius".to_string()).to_string(),
            "invalid value: negative radius"
        );
        assert_eq!(
            Error::NotFound("tileset".to_string()).to_string(),
            "not found: tileset"
        );
        assert_eq!(
            Error::Asset("water.glyphmat.ron".to_string()).to_string(),
            "asset error: water.glyphmat.ron"
        );
    }
}
