//! Vertical slice game: explorable 2.5D ruins, NPC dialog, menus,
//! settings, turn-based battle, audio, save/load, and deterministic replay.

#[cfg(feature = "editor")]
pub mod editor_host;
pub mod plugin;
pub mod settings;
pub mod sim;
pub mod ui;

pub use plugin::VerticalSlicePlugin;
pub use settings::{
    SETTINGS_ROWS, SettingsChange, SettingsRow, cycle_settings_row, settings_label,
};
pub use sim::{BattleAction, SliceMode, SliceSaveData, SliceSim};
pub use ui::{build_ui_tree, render_slice_ui, verify_all_screens_readability};
