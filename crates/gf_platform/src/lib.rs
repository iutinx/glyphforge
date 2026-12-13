//! Platform layer: the traits every platform provides, and the winit backend.
//!
//! Layer L1. Owns the traits `PlatformWindow`, `PlatformInput`,
//! `PlatformFs`, `PlatformClock` and `PlatformDirs`, the winit backend, save
//! and config directory resolution, clipboard access, fullscreen and DPI
//! handling, and gamepad polling (that last one arrives with the input
//! layer in milestone 2).
//!
//! Must not: know about rendering, the ECS or game logic.
//!
//! # The main thread
//!
//! The window and the event loop live on the main thread. macOS requires it
//! (docs/architecture.md 5.4), so [`Platform::run`] must be called from the
//! thread that created the process, and nothing here may move the event loop
//! elsewhere.
//!
//! # Window handles
//!
//! The window is exposed to higher layers as a
//! [`NativeWindowHandle`](window::NativeWindowHandle): a pair of
//! `raw-window-handle` traits, not a winit type. That keeps `gf_gpu` free of
//! any dependency on this crate, which matters because both sit in layer L1.

pub mod clock;
pub mod config;
pub mod dirs;
pub mod error;
pub mod events;
pub mod fs;
pub mod gamepad;
pub mod input;
pub mod platform;
pub mod window;

pub use error::{PlatformError, Result};
