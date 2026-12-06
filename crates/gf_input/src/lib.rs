//! Raw input to actions, contexts, rebinding.
//!
//! Layer L3 (docs/architecture.md section 4.3).
//!
//! Owns: `ActionMap`, the `InputContext` stack, binding definitions and
//! rebinding, active-device detection, prompt naming for the UI, and
//! per-tick `ActionFrame` generation.
//!
//! Exposes: `Actions`, `ActionEvent`; produces `gf_sim::ActionFrame` values
//! each tick, so it depends on the lower layer `gf_sim`.
//!
//! Must not: access windows directly. It consumes raw input events.
