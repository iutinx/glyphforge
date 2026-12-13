//! Project tooling for Glyphforge.
//!
//! Currently one job: mechanical enforcement of the crate layer rules from
//! docs/architecture.md section 4.3.
//!
//! ```text
//! cargo run -p gf_cli -- layers
//! ```

pub mod layering;
pub mod package;
