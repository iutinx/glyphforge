//! Error types for the editor crate.

/// Errors returned by editor hosting, rendering, or asset save-back.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum EditorError {
    /// A GPU or shader validation error occurred.
    #[error("editor GPU error: {0}")]
    Gpu(#[from] gf_gpu::GpuError),

    /// A renderer error occurred while drawing the scene viewport.
    #[error("editor render error: {0}")]
    Render(#[from] gf_render::RenderError),

    /// A platform or windowing error occurred.
    #[error("editor platform error: {0}")]
    Platform(String),

    /// A reflection or command error occurred.
    #[error("editor command error: {0}")]
    Command(String),

    /// An I/O or serialization error occurred while saving or loading editor/asset files.
    #[error("editor I/O error: {0}")]
    Io(String),
}
