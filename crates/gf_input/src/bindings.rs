//! The bindings: what the keys do.
//!
//! The bindings are a data file: the actions the game has, and the
//! contexts that say which key does what (docs/architecture.md 12.1).
//! They are RON, they carry their version, and they are loaded through
//! the asset layer, so a change to them is noticed while the game runs.

use std::any::Any;
use std::path::Path;

use gf_assets::{AssetError, AssetLoader, FileSource, Versioned, read_versioned};
use gf_platform::events::{GamepadAxis, GamepadButton, Key, MouseButton};
use serde::{Deserialize, Serialize};

use crate::actions::{Action, ActionMap};

/// The version of the format of the bindings file.
pub const BINDINGS_FILE_VERSION: u32 = 1;

/// What a key or a button does.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Binding {
    /// A key presses an action.
    Key {
        /// The action it presses.
        action: String,
        /// The key.
        key: Key,
    },
    /// A mouse button presses an action.
    Mouse {
        /// The action it presses.
        action: String,
        /// The button.
        button: MouseButton,
    },
    /// A key moves an axis.
    Axis {
        /// The action it moves.
        action: String,
        /// The key.
        key: Key,
        /// Which way it moves it: -1 or 1.
        direction: i8,
    },
    /// A gamepad button presses an action.
    GamepadButton {
        /// The action it presses.
        action: String,
        /// The gamepad button.
        button: GamepadButton,
    },
    /// A gamepad analog axis moves an action in one direction.
    GamepadAxis {
        /// The action it moves.
        action: String,
        /// The gamepad axis.
        axis: GamepadAxis,
        /// Which way it moves it: `-1` or `1`.
        direction: i8,
    },
}

impl Binding {
    /// The action the binding does.
    #[must_use]
    pub fn action(&self) -> &str {
        match self {
            Self::Key { action, .. }
            | Self::Mouse { action, .. }
            | Self::Axis { action, .. }
            | Self::GamepadButton { action, .. }
            | Self::GamepadAxis { action, .. } => action,
        }
    }
}

/// A context: the bindings of one situation.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Context {
    /// The name of the context.
    pub name: String,
    /// The bindings of the context.
    pub bindings: Vec<Binding>,
    /// Whether the contexts below it also see the events.
    pub passes_through: bool,
}

impl Context {
    /// A context that takes the events for itself.
    #[must_use]
    pub fn new(name: impl Into<String>, bindings: Vec<Binding>) -> Self {
        Self {
            name: name.into(),
            bindings,
            passes_through: false,
        }
    }

    /// A context that lets the ones below it see the events too.
    #[must_use]
    pub fn passing_through(name: impl Into<String>, bindings: Vec<Binding>) -> Self {
        Self {
            name: name.into(),
            bindings,
            passes_through: true,
        }
    }
}

/// The bindings file: the actions and the contexts.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Bindings {
    /// The version of the format.
    pub version: u32,
    /// The actions of the game.
    pub actions: Vec<Action>,
    /// The contexts of the game.
    pub contexts: Vec<Context>,
}

impl Versioned for Bindings {
    const VERSION: u32 = BINDINGS_FILE_VERSION;
}

impl Bindings {
    /// The map of the actions of the file.
    #[must_use]
    pub fn action_map(&self) -> ActionMap {
        let mut map = ActionMap::new();
        for action in &self.actions {
            map.add(action.clone());
        }
        map
    }

    /// The context of a name.
    #[must_use]
    pub fn context(&self, name: &str) -> Option<&Context> {
        self.contexts.iter().find(|context| context.name == name)
    }
}

/// The loader of the bindings file.
#[derive(Clone, Copy, Debug, Default)]
pub struct BindingsLoader;

impl AssetLoader for BindingsLoader {
    fn extension(&self) -> &'static str {
        "ron"
    }

    fn load(
        &self,
        bytes: &[u8],
        path: &Path,
        files: &dyn FileSource,
    ) -> Result<Box<dyn Any>, AssetError> {
        let bindings: Bindings = read_versioned(
            bytes,
            path,
            &[],
            files.is_strict(),
            &["actions", "contexts"],
        )?;
        if bindings.actions.is_empty() {
            return Err(AssetError::Parse {
                path: path.to_path_buf(),
                message: "the bindings file has no actions".to_owned(),
            });
        }
        Ok(Box::new(bindings))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use gf_platform::events::NamedKey;

    /// The bindings of a small game.
    fn sample() -> Bindings {
        Bindings {
            version: BINDINGS_FILE_VERSION,
            actions: vec![
                Action::button("confirm"),
                Action::axis("move_up"),
                Action::axis("move_down"),
            ],
            contexts: vec![Context::new(
                "gameplay",
                vec![
                    Binding::Key {
                        action: "confirm".to_owned(),
                        key: Key::Named(NamedKey::Enter),
                    },
                    Binding::Axis {
                        action: "move_up".to_owned(),
                        key: Key::Named(NamedKey::ArrowUp),
                        direction: 1,
                    },
                    Binding::Axis {
                        action: "move_down".to_owned(),
                        key: Key::Named(NamedKey::ArrowDown),
                        direction: -1,
                    },
                ],
            )],
        }
    }

    #[test]
    fn the_bindings_survive_the_round_trip() {
        let bindings = sample();
        let text = ron::to_string(&bindings).expect("the bindings are written");
        let read: Bindings = ron::from_str(&text).expect("the bindings are read");
        assert_eq!(read, bindings);
    }

    #[test]
    fn the_file_carries_its_version() {
        assert_eq!(Bindings::VERSION, BINDINGS_FILE_VERSION);
        let bindings = sample();
        assert_eq!(bindings.version, BINDINGS_FILE_VERSION);
    }

    #[test]
    fn the_actions_of_the_file_are_a_map() {
        let bindings = sample();
        let map = bindings.action_map();

        assert_eq!(map.len(), 3);
        assert!(map.id_of("confirm").is_some());
        assert!(map.id_of("nothing").is_none());
    }

    #[test]
    fn the_context_of_a_name_is_found() {
        let bindings = sample();
        assert!(bindings.context("gameplay").is_some());
        assert!(bindings.context("battle").is_none());
    }

    #[test]
    fn a_binding_names_the_action_it_does() {
        let binding = Binding::Key {
            action: "confirm".to_owned(),
            key: Key::Named(NamedKey::Enter),
        };
        assert_eq!(binding.action(), "confirm");
    }

    #[test]
    fn a_file_without_actions_is_refused() {
        let directory =
            std::env::temp_dir().join(format!("gf_input_bindings_{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("the directory is made");
        let path = directory.join("bindings.ron");
        std::fs::write(&path, "(version: 1, actions: [], contexts: [])")
            .expect("the file is written");

        let mut server = gf_assets::AssetServer::new();
        server.add_loader(Box::new(BindingsLoader));
        let handle = server.load::<Bindings>(&path);

        assert!(server.get(&handle).is_none(), "the bindings are not loaded");
        assert!(matches!(
            server.drain_events().first(),
            Some(gf_assets::AssetEvent::Failed { .. })
        ));

        let _ = std::fs::remove_dir_all(&directory);
    }
}
