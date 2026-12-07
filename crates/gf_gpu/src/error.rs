//! Errors raised by the GPU layer.

use thiserror::Error;

/// Something the GPU could not do.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum GpuError {
    /// No adapter could be requested.
    #[error("could not request an adapter: {0}")]
    RequestAdapter(#[from] wgpu::RequestAdapterError),

    /// The adapter could not give us a device.
    #[error("could not request a device: {0}")]
    RequestDevice(#[from] wgpu::RequestDeviceError),

    /// The surface could not be created.
    #[error("could not create a surface: {0}")]
    CreateSurface(#[from] wgpu::CreateSurfaceError),

    /// No adapter matched the requested preferences.
    #[error("no adapter matched the requested preferences")]
    NoMatchingAdapter,

    /// The adapter cannot present to this surface.
    #[error("the surface is not supported by this adapter")]
    UnsupportedSurface,

    /// A shader did not compile or validate.
    #[error("shader validation failed: {0}")]
    ShaderValidation(String),

    /// A shader did not validate.
    #[error(transparent)]
    Shader(#[from] crate::shader::ShaderError),

    /// The surface was lost and has to be recreated.
    #[error("the surface was lost")]
    SurfaceLost,
}

/// Result alias using the GPU error type.
pub type Result<T, E = GpuError> = core::result::Result<T, E>;
