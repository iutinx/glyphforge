//! Rebinding: the next key or button becomes the binding of an action
//! (docs/architecture.md 12.1).
//!
//! The bindings of a game are a file (the `bindings.ron` of its assets), and
//! the file of the user is read on top of it (docs/architecture.md 12.4).
//! This module is the middle of that: a session that listens to the next
//! event of the player and turns it into a [`Binding`], which the game
//! writes into the user's file.
//!
//! A session is begun for one action, and it ends with the first key, mouse
//! button or gamepad button that is pressed. The escape key cancels it,
//! which is what a player expects of a screen that says "press a key".

use gf_platform::events::{Key, NamedKey, RawInputEvent};

use crate::bindings::{BINDINGS_FILE_VERSION, Binding, Bindings};

/// A session of rebinding one action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RebindSession {
    /// The action being rebound.
    action: String,
    /// Whether the session is over: a binding was captured, or it was
    /// cancelled.
    over: bool,
    /// Whether the player cancelled it.
    cancelled: bool,
}

impl RebindSession {
    /// A session for the action, waiting for the next key or button.
    #[must_use]
    pub fn begin(action: impl Into<String>) -> Self {
        Self {
            action: action.into(),
            over: false,
            cancelled: false,
        }
    }

    /// The action being rebound.
    #[must_use]
    pub fn action(&self) -> &str {
        &self.action
    }

    /// Whether the session is over.
    #[must_use]
    pub fn is_over(&self) -> bool {
        self.over
    }

    /// Whether the player cancelled it.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    /// The next key or button of the event becomes the binding of the
    /// action.
    ///
    /// `None` while the player has not pressed anything, and after the
    /// session is over. The escape key ends the session without a binding:
    /// that is the cancel of a screen that says "press a key".
    #[must_use]
    pub fn capture(&mut self, event: &RawInputEvent) -> Option<Binding> {
        if self.over {
            return None;
        }
        let action = self.action.clone();
        let binding = match event {
            RawInputEvent::Key {
                key,
                pressed: true,
                repeat: false,
                ..
            } => {
                if *key == Key::Named(NamedKey::Escape) {
                    self.over = true;
                    self.cancelled = true;
                    return None;
                }
                Binding::Key { action, key: *key }
            }
            RawInputEvent::MouseButton {
                button,
                pressed: true,
            } => Binding::Mouse {
                action,
                button: *button,
            },
            RawInputEvent::GamepadButton {
                button,
                pressed: true,
                ..
            } => Binding::GamepadButton {
                action,
                button: *button,
            },
            _ => return None,
        };
        self.over = true;
        Some(binding)
    }
}

/// The bindings of a game with the ones of the user over them.
///
/// The file of the user says what the player has rebound; the file of the
/// project says the rest. A binding of the user replaces the bindings of
/// the project of the same action in the same context, and the actions the
/// user has not touched keep the bindings of the project
/// (docs/architecture.md 12.4). The contexts of the project are kept: the
/// user rebinds an action, and not the shape of the contexts.
#[must_use]
pub fn merged(project: &Bindings, user: &Bindings) -> Bindings {
    let mut contexts = project.contexts.clone();
    for context in &mut contexts {
        let Some(user_context) = user.context(&context.name) else {
            continue;
        };
        let rebound: Vec<&str> = user_context.bindings.iter().map(Binding::action).collect();
        context
            .bindings
            .retain(|binding| !rebound.contains(&binding.action()));
        context
            .bindings
            .extend(user_context.bindings.iter().cloned());
    }
    Bindings {
        version: BINDINGS_FILE_VERSION,
        actions: project.actions.clone(),
        contexts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use gf_platform::events::{GamepadButton, MouseButton};

    use crate::bindings::Context;

    /// The event of a key pressed.
    fn key(key: Key) -> RawInputEvent {
        RawInputEvent::Key {
            key,
            pressed: true,
            repeat: false,
            text: None,
        }
    }

    #[test]
    fn the_next_key_becomes_the_binding() {
        let mut session = RebindSession::begin("jump");
        assert_eq!(session.action(), "jump");
        // A key that is not pressed yet says nothing, and the session waits.
        assert!(
            session
                .capture(&RawInputEvent::Key {
                    key: Key::Named(NamedKey::Space),
                    pressed: false,
                    repeat: false,
                    text: None,
                })
                .is_none()
        );
        assert!(!session.is_over());
        assert_eq!(
            session.capture(&key(Key::Named(NamedKey::Space))),
            Some(Binding::Key {
                action: "jump".to_owned(),
                key: Key::Named(NamedKey::Space)
            })
        );
        assert!(session.is_over());
        assert!(
            session.capture(&key(Key::Named(NamedKey::Enter))).is_none(),
            "the session is over"
        );
    }

    #[test]
    fn a_key_that_is_held_does_not_rebind() {
        // The repeat of a key is the key still held: a player who holds a
        // key while the screen opens must not rebind it to itself.
        let mut session = RebindSession::begin("jump");
        let repeat = RawInputEvent::Key {
            key: Key::Named(NamedKey::Space),
            pressed: true,
            repeat: true,
            text: None,
        };
        assert!(session.capture(&repeat).is_none());
        assert!(!session.is_over());
    }

    #[test]
    fn a_mouse_button_and_a_gamepad_button_rebind_too() {
        let mut session = RebindSession::begin("fire");
        assert_eq!(
            session.capture(&RawInputEvent::MouseButton {
                button: MouseButton::Left,
                pressed: true,
            }),
            Some(Binding::Mouse {
                action: "fire".to_owned(),
                button: MouseButton::Left
            })
        );

        let mut session = RebindSession::begin("jump");
        assert_eq!(
            session.capture(&RawInputEvent::GamepadButton {
                id: 0,
                button: GamepadButton::South,
                pressed: true,
            }),
            Some(Binding::GamepadButton {
                action: "jump".to_owned(),
                button: GamepadButton::South
            })
        );
    }

    #[test]
    fn the_escape_key_cancels_the_session() {
        let mut session = RebindSession::begin("jump");
        assert!(
            session
                .capture(&key(Key::Named(NamedKey::Escape)))
                .is_none()
        );
        assert!(session.is_over());
        assert!(session.is_cancelled());
    }

    #[test]
    fn the_bindings_of_the_user_are_over_the_ones_of_the_project() {
        let project = Bindings {
            version: crate::bindings::BINDINGS_FILE_VERSION,
            actions: vec![crate::actions::Action::button("jump")],
            contexts: vec![Context::new(
                "gameplay",
                vec![Binding::Key {
                    action: "jump".to_owned(),
                    key: Key::Named(NamedKey::Space),
                }],
            )],
        };
        let user = Bindings {
            version: crate::bindings::BINDINGS_FILE_VERSION,
            actions: vec![crate::actions::Action::button("jump")],
            contexts: vec![Context::new(
                "gameplay",
                vec![Binding::Key {
                    action: "jump".to_owned(),
                    key: Key::Named(NamedKey::Function(1)),
                }],
            )],
        };

        let merged = merged(&project, &user);
        let gameplay = merged.context("gameplay").expect("the context is there");
        assert_eq!(
            gameplay.bindings,
            vec![Binding::Key {
                action: "jump".to_owned(),
                key: Key::Named(NamedKey::Function(1))
            }],
            "the binding of the user is the one that counts"
        );
    }

    #[test]
    fn an_action_the_user_has_not_touched_keeps_the_binding_of_the_project() {
        let project = Bindings {
            version: crate::bindings::BINDINGS_FILE_VERSION,
            actions: vec![
                crate::actions::Action::button("jump"),
                crate::actions::Action::button("fire"),
            ],
            contexts: vec![Context::new(
                "gameplay",
                vec![
                    Binding::Key {
                        action: "jump".to_owned(),
                        key: Key::Named(NamedKey::Space),
                    },
                    Binding::Key {
                        action: "fire".to_owned(),
                        key: Key::Named(NamedKey::Function(2)),
                    },
                ],
            )],
        };
        let user = Bindings {
            version: crate::bindings::BINDINGS_FILE_VERSION,
            actions: vec![crate::actions::Action::button("jump")],
            contexts: vec![Context::new(
                "gameplay",
                vec![Binding::Key {
                    action: "jump".to_owned(),
                    key: Key::Named(NamedKey::Function(1)),
                }],
            )],
        };

        let merged = merged(&project, &user);
        let gameplay = merged.context("gameplay").expect("the context is there");
        assert!(
            gameplay.bindings.iter().any(|binding| {
                binding.action() == "fire"
                    && matches!(
                        binding,
                        Binding::Key {
                            key: Key::Named(NamedKey::Function(2)),
                            ..
                        }
                    )
            }),
            "the action the user has not touched keeps the binding of the project"
        );
    }
}
