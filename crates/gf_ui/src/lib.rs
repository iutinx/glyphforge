//! In-game ASCII UI toolkit: widgets, layout, themes, focus.
//!
//! Layer L4 (docs/architecture.md section 4.3).
//!
//! Owns: the in-game UI toolkit: widget tree, layout, styles and themes,
//! focus navigation, UI animation, cell text shaping (wide characters,
//! spans) and draw-list output into a UI cell layer.
//!
//! Exposes: `UiPlugin`, `Widget`, `UiTree`, `Theme`, `UiEvent`.
//!
//! Must not: depend on egui (editor only) or mutate the sim directly. It
//! emits `UiEvent`s that game systems turn into sim commands.
