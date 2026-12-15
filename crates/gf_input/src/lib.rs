//! Raw input to actions, contexts, rebinding.
//!
//! Layer L3 (docs/architecture.md section 4.3).
//!
//! Owns: the `ActionMap`, the `InputContext` stack, binding definitions
//! (RON), rebinding, active-device detection (keyboard vs gamepad),
//! glyph/prompt naming for UI, per-tick `ActionFrame` generation.
//!
//! Exposes: `Actions`, `ActionEvent`; produces `gf_sim::ActionFrame`
//! values each tick, so it depends on the lower layer `gf_sim`.
//!
//! Must not: access windows directly. It consumes `RawInputEvent`.
//!
//! # The shape of the layer
//!
//! - [`actions`] is the map of the actions: the names the game knows
//!   them by, and the numbers the simulation sees.
//! - [`bindings`] is the bindings file: the actions, and the contexts
//!   that say which key does what. It is a data file with a version,
//!   loaded through the asset layer, so a change to it is noticed while
//!   the game runs.
//! - [`context`] is the stack of the contexts. The one on the top is in
//!   charge, and it can stop the ones below it from seeing the events.
//! - [`mapper`] turns the raw events into the frame of a tick.
//!
//! The gamepad half waits for `gf_platform` to poll one: the raw events
//! of a stick are not here yet, and the bindings file has a place for
//! them.

pub mod actions;
pub mod bindings;
pub mod context;
pub mod mapper;
pub mod prompts;
pub mod rebind;

pub use actions::{Action, ActionKind, ActionMap};
pub use bindings::{BINDINGS_FILE_VERSION, Binding, Bindings, BindingsLoader, Context};
pub use context::ContextStack;
pub use mapper::{Actions, ActiveDevice};
pub use prompts::{PROMPT_TABLE_FILE_VERSION, PromptTable, PromptTableFile, PromptTableLoader};
pub use rebind::{RebindSession, merged};

pub use gf_sim::input::ActionFrame;
