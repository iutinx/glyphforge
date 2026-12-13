//! In-game ASCII UI toolkit: widgets, layout, themes, focus.
//!
//! Layer L4 (`docs/architecture.md` §4.3).
//!
//! Owns: the in-game UI toolkit: retained widget tree, integer cell layout
//! (ADR 0006), styles and themes, spatial focus navigation, UI animation,
//! cell text shaping (wide characters, spans, localization), WCAG contrast
//! checking, and draw-list output into a protected [`gf_cellgrid::CellBuffer`].
//!
//! Must not: depend on `egui` (editor only), `wgpu`, `gf_gpu`, or `gf_render`,
//! or mutate simulation state directly.

pub mod anim;
pub mod builder;
pub mod canvas;
pub mod contrast;
pub mod events;
pub mod focus;
pub mod glyph_art;
pub mod layout;
pub mod state;
pub mod text;
pub mod theme;
pub mod tree;
pub mod widgets;

pub use anim::{AnimDir, UiAnimKind, UiAnimState};
pub use builder::{
    NodeBuilder, bar, button, column, dialog, divider, label, menu, panel, panel_with_backplate,
    prompt_bar, row, spacer, tabs, typewriter_label,
};
pub use canvas::{BackplateMode, BoxGlyphs, Rect, UiCanvas};
pub use contrast::{
    MIN_WCAG_CONTRAST, ReadabilityReport, check_ui_readability, composite_over, contrast_ratio,
    relative_luminance,
};
pub use events::{NodeId, UiEvent};
pub use focus::{FocusCandidate, FocusDir, FocusOverrides, FocusState, find_next_focus};
pub use glyph_art::{GLYPH_ART_FILE_VERSION, GlyphArt, GlyphArtFile, GlyphArtLoader};
pub use layout::{Align, Edges, FlexDir, Justify, LayoutNode, LayoutStyle, SizeMode, solve_layout};
pub use state::UiState;
pub use text::{
    RichSpan, RichText, STRING_TABLE_FILE_VERSION, StringTable, StringTableFile, StringTableLoader,
    Text, TextAlign, grapheme_count, grapheme_width, text_display_width, truncate_graphemes,
    wrap_text,
};
pub use theme::{THEME_FILE_VERSION, Theme, ThemeBackplate, ThemeFile, ThemeLoader};
pub use tree::{UiNode, UiTree};
pub use widgets::{DividerDir, MenuItem, PromptEntry, TabPage, TooltipSide, Widget};
