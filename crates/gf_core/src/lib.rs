//! Foundation crate for Glyphforge: layer L0.
//!
//! Owns: math types (re-exported `glam`), stable ID types, time types, error
//! types, logging setup, the deterministic RNG and `libm`-based deterministic
//! math helpers (docs/architecture.md 4.2).
//!
//! Must not: depend on any other `gf_*` crate, or on GPU/window crates.
//!
//! # Determinism
//!
//! Everything on the simulation path must produce the same results on every
//! supported platform (docs/architecture.md 6.2). Two modules exist for that:
//!
//! - [`random::SimRng`] is the only source of randomness allowed in sim code.
//!   Its algorithm is pinned by golden vectors in its tests.
//! - [`dmath`] wraps `libm` for the transcendental functions, whose results
//!   are not guaranteed to agree between platforms.
//!
//! `+`, `-`, `*`, `/` and `sqrt` on `f32`/`f64` need no wrapper: they are
//! IEEE-754 operations, and Rust neither fuses multiply-add nor enables
//! fast-math.

pub mod dmath;
pub mod errors;
pub mod fixed;
pub mod ids;
pub mod logging;
pub mod random;
pub mod time;

pub use glam;

pub use fixed::{SUB, Vec2Fx};

/// Commonly used items.
pub mod prelude {
    pub use crate::errors::{Error, Result};
    pub use crate::ids::{AssetId, SimId};
    pub use crate::random::{RenderRng, SimRng};
    pub use crate::time::{DEFAULT_SIM_HZ, Tick};
    pub use glam::{IVec2, IVec3, Mat2, Mat3, Mat4, Quat, UVec2, Vec2, Vec3, Vec4};
}
