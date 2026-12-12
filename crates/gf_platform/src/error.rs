//! Errors raised by the platform layer.

use thiserror::Error;

use crate::fs::UserDirKind;

/// Something the platform could not do.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum PlatformError {
    /// The window could not be created or configured.
    #[error("window error: {0}")]
    Window(#[from] winit::error::OsError),

    /// The event loop could not be created.
    #[error("event loop error: {0}")]
    EventLoop(#[from] winit::error::EventLoopError),

    /// A configuration value was not acceptable.
    #[error("invalid configuration: {0}")]
    InvalidConfig(String),

    /// A file could not be read or written.
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),

    /// No user directory is available for this platform.
    #[error("no user directory available for {kind:?}")]
    NoUserDir {
        /// The kind of directory that was requested.
        kind: UserDirKind,
    },

    /// The user asked for help instead of running.
    #[error("help requested")]
    HelpRequested,
}

/// Result alias using the platform error type.
pub type Result<T, E = PlatformError> = core::result::Result<T, E>;
