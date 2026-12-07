//! The GPU layer: a thin wrapper over `wgpu`.
//!
//! Layer L1. Owns the instance, adapter, device and queue; the surfaces and
//! their lifecycle; buffers, textures and pipelines; WGSL loading with
//! validation; GPU timestamp queries; and a headless context for tests.
//!
//! Must not: know about cells, glyphs, the ECS or assets. It takes bytes and
//! descriptors (docs/architecture.md 4.2).
//!
//! Everything visual above this layer describes *what* to draw, never *how* to
//! talk to the driver.

pub mod config;
pub mod context;
pub mod error;
pub mod surface;

pub use context::GpuContext;
pub use error::{GpuError, Result};
pub use surface::{AcquireOutcome, GpuSurface, PresentPolicy, SkipReason};
