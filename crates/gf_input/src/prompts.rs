//! Device-aware UI prompt tables (`*.prompts.ron`).
//!
//! Maps `(ActiveDevice, action_name)` pairs to short display labels such as
//! `"[Enter]"` or `"(A)"`, so the UI renders only the active device's hints
//! (`docs/architecture.md` §10.5).

use std::any::Any;
use std::collections::BTreeMap;
use std::path::Path;

use gf_assets::{AssetError, AssetLoader, FileSource, Migration, Versioned, read_versioned};
use serde::{Deserialize, Serialize};

use crate::mapper::ActiveDevice;

/// Current version of the `*.prompts.ron` format.
pub const PROMPT_TABLE_FILE_VERSION: u32 = 1;

/// On-disk RON representation of a UI prompt table.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptTableFile {
    /// Format version.
    pub version: u32,
    /// Action-to-prompt labels for keyboard & mouse.
    pub keyboard_mouse: BTreeMap<String, String>,
    /// Action-to-prompt labels for gamepad.
    pub gamepad: BTreeMap<String, String>,
}

impl Default for PromptTableFile {
    fn default() -> Self {
        Self {
            version: PROMPT_TABLE_FILE_VERSION,
            keyboard_mouse: BTreeMap::new(),
            gamepad: BTreeMap::new(),
        }
    }
}

impl Versioned for PromptTableFile {
    const VERSION: u32 = PROMPT_TABLE_FILE_VERSION;
}

/// Runtime prompt lookup table loaded from `*.prompts.ron`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PromptTable {
    keyboard_mouse: BTreeMap<String, String>,
    gamepad: BTreeMap<String, String>,
}

impl PromptTable {
    /// Builds a `PromptTable` from its parsed file representation.
    #[must_use]
    pub fn from_file(file: PromptTableFile) -> Self {
        Self {
            keyboard_mouse: file.keyboard_mouse,
            gamepad: file.gamepad,
        }
    }

    /// Built-in fallback prompt table for standard `ui.*` actions.
    #[must_use]
    pub fn default_builtin() -> Self {
        let mut keyboard_mouse = BTreeMap::new();
        keyboard_mouse.insert("ui.confirm".to_owned(), "[Enter]".to_owned());
        keyboard_mouse.insert("ui.cancel".to_owned(), "[Esc]".to_owned());
        keyboard_mouse.insert("ui.up".to_owned(), "[Up]".to_owned());
        keyboard_mouse.insert("ui.down".to_owned(), "[Down]".to_owned());
        keyboard_mouse.insert("ui.left".to_owned(), "[Left]".to_owned());
        keyboard_mouse.insert("ui.right".to_owned(), "[Right]".to_owned());
        keyboard_mouse.insert("ui.tab_next".to_owned(), "[Tab]".to_owned());
        keyboard_mouse.insert("ui.tab_prev".to_owned(), "[Shift+Tab]".to_owned());

        let mut gamepad = BTreeMap::new();
        gamepad.insert("ui.confirm".to_owned(), "(A)".to_owned());
        gamepad.insert("ui.cancel".to_owned(), "(B)".to_owned());
        gamepad.insert("ui.up".to_owned(), "(D-Up)".to_owned());
        gamepad.insert("ui.down".to_owned(), "(D-Down)".to_owned());
        gamepad.insert("ui.left".to_owned(), "(D-Left)".to_owned());
        gamepad.insert("ui.right".to_owned(), "(D-Right)".to_owned());
        gamepad.insert("ui.tab_next".to_owned(), "(RB)".to_owned());
        gamepad.insert("ui.tab_prev".to_owned(), "(LB)".to_owned());

        Self {
            keyboard_mouse,
            gamepad,
        }
    }

    /// Looks up the prompt label for an action on `device`.
    #[must_use]
    pub fn get(&self, device: ActiveDevice, action: &str) -> Option<&str> {
        let map = match device {
            ActiveDevice::KeyboardMouse => &self.keyboard_mouse,
            ActiveDevice::Gamepad => &self.gamepad,
        };
        map.get(action).map(String::as_str)
    }

    /// Inserts or overrides a prompt label for `(device, action)`.
    pub fn set(
        &mut self,
        device: ActiveDevice,
        action: impl Into<String>,
        label: impl Into<String>,
    ) {
        let map = match device {
            ActiveDevice::KeyboardMouse => &mut self.keyboard_mouse,
            ActiveDevice::Gamepad => &mut self.gamepad,
        };
        map.insert(action.into(), label.into());
    }
}

/// Asset loader for `*.prompts.ron` prompt tables.
#[derive(Debug, Default)]
pub struct PromptTableLoader;

impl PromptTableLoader {
    /// Migration chain for prompt tables (empty at v1).
    #[must_use]
    pub fn migrations() -> &'static [Migration] {
        &[]
    }
}

impl AssetLoader for PromptTableLoader {
    fn extension(&self) -> &'static str {
        "ron"
    }

    fn load(
        &self,
        bytes: &[u8],
        path: &Path,
        files: &dyn FileSource,
    ) -> Result<Box<dyn Any>, AssetError> {
        let file: PromptTableFile = read_versioned(
            bytes,
            path,
            Self::migrations(),
            files.is_strict(),
            &["keyboard_mouse"],
        )?;
        Ok(Box::new(PromptTable::from_file(file)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_table_round_trips_through_read_versioned() {
        let file = PromptTableFile {
            version: PROMPT_TABLE_FILE_VERSION,
            keyboard_mouse: BTreeMap::from([("ui.confirm".to_owned(), "[Enter]".to_owned())]),
            gamepad: BTreeMap::from([("ui.confirm".to_owned(), "(A)".to_owned())]),
        };
        let encoded =
            ron::ser::to_string_pretty(&file, ron::ser::PrettyConfig::default()).expect("encode");
        let decoded: PromptTableFile = read_versioned(
            encoded.as_bytes(),
            Path::new("test.prompts.ron"),
            PromptTableLoader::migrations(),
            true,
            &[],
        )
        .expect("decode");
        assert_eq!(file, decoded);

        let table = PromptTable::from_file(decoded);
        assert_eq!(
            table.get(ActiveDevice::KeyboardMouse, "ui.confirm"),
            Some("[Enter]")
        );
        assert_eq!(table.get(ActiveDevice::Gamepad, "ui.confirm"), Some("(A)"));
    }

    #[test]
    fn builtin_table_covers_standard_ui_actions() {
        let table = PromptTable::default_builtin();
        for action in [
            "ui.confirm",
            "ui.cancel",
            "ui.up",
            "ui.down",
            "ui.left",
            "ui.right",
            "ui.tab_next",
            "ui.tab_prev",
        ] {
            assert!(table.get(ActiveDevice::KeyboardMouse, action).is_some());
            assert!(table.get(ActiveDevice::Gamepad, action).is_some());
        }
    }
}
