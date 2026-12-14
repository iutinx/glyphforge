//! Convenience bundle of runtime UI state (tree, themes, strings, prompts, events).

use gf_cellgrid::{CellBuffer, GlyphTable};
use gf_input::{ActiveDevice, PromptTable};
use gf_world::GraphicsSettings;

use crate::events::UiEvent;
use crate::text::StringTable;
use crate::theme::Theme;
use crate::tree::UiTree;

/// Combined runtime UI state for an application or screen.
#[derive(Clone, Debug)]
pub struct UiState {
    /// Retained UI widget tree.
    pub tree: UiTree,
    /// Primary UI theme.
    pub theme: Theme,
    /// High-contrast accessibility theme.
    pub high_contrast_theme: Theme,
    /// Localization string table.
    pub strings: StringTable,
    /// Device-aware prompt table.
    pub prompts: PromptTable,
    /// Events emitted on the most recent UI update.
    pub events: Vec<UiEvent>,
    /// Whether the UI overlay is currently active.
    pub active: bool,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            tree: UiTree::new(),
            theme: Theme::default_builtin(),
            high_contrast_theme: Theme::high_contrast_builtin(),
            strings: StringTable::default(),
            prompts: PromptTable::default_builtin(),
            events: Vec::new(),
            active: false,
        }
    }
}

impl UiState {
    /// Returns the active theme based on [`GraphicsSettings::high_contrast_ui`].
    #[must_use]
    pub fn active_theme(&self, settings: &GraphicsSettings) -> &Theme {
        if settings.high_contrast_ui {
            &self.high_contrast_theme
        } else {
            &self.theme
        }
    }

    /// Runs layout and renders the UI tree into `buffer` when `self.active` is true.
    pub fn layout_and_render(
        &mut self,
        buffer: &mut CellBuffer,
        glyph_table: &GlyphTable,
        settings: &GraphicsSettings,
        active_device: ActiveDevice,
    ) {
        if !self.active {
            return;
        }
        let cols = u16::try_from(buffer.width()).unwrap_or(u16::MAX);
        let rows = u16::try_from(buffer.height()).unwrap_or(u16::MAX);
        self.tree.layout(
            cols,
            rows,
            &self.strings,
            Some((&self.prompts, active_device)),
        );
        let theme = if settings.high_contrast_ui {
            &self.high_contrast_theme
        } else {
            &self.theme
        };
        self.tree.render(
            buffer,
            glyph_table,
            theme,
            &self.strings,
            Some((&self.prompts, active_device)),
        );
    }
}
