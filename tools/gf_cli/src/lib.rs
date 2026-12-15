//! Project tooling for Glyphforge.
//!
//! The jobs of the tools of the engine (docs/architecture.md 4.1, 11.5,
//! 13.10): the mechanical enforcement of the crate layer rules, the
//! scaffold of a project, and the assembly of a release bundle.
//!
//! ```text
//! cargo run -p gf_cli -- layers
//! cargo run -p gf_cli -- new my_game
//! cargo run -p gf_cli -- package --bin <executable> --out dist
//! ```

pub mod layering;
pub mod package;
pub mod scaffold;
