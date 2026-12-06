//! Platform traits and the winit backend.
//!
//! Layer L1 (docs/architecture.md section 4.3).
//!
//! Owns: the traits `PlatformWindow`, `PlatformInput`, `PlatformFs`,
//! `PlatformClock` and `PlatformDirs`; the winit backend; save and config
//! directory resolution; clipboard; fullscreen and DPI handling; gamepad
//! polling.
//!
//! Exposes: `Platform`, raw input and window event types, and the native
//! window handle needed to create a wgpu surface.
//!
//! Must not: know about rendering, ECS or game logic.
