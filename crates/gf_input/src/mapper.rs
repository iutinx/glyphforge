//! The mapper: the raw events in, the actions of a tick out.
//!
//! The path of the input is (docs/architecture.md 12.1):
//!
//! ```text
//! winit events -> RawInputEvent -> the actions of the frame -> ActionFrame -> SimInput
//! ```
//!
//! The mapper is the middle of it. It holds the bindings of the contexts
//! that are on the stack, remembers what is held, and gives the frame of
//! the tick: the actions that went down, the ones that are held, the
//! ones that came up, and the axes in whole numbers.

use std::collections::BTreeSet;

use gf_platform::events::{Key, MouseButton, RawInputEvent};
use gf_sim::input::ActionFrame;

use crate::actions::{ActionKind, ActionMap};
use crate::bindings::{Binding, Context};
use crate::context::ContextStack;

/// Turns the raw events into the actions of a tick.
#[derive(Clone, Debug)]
pub struct Actions {
    /// The actions of the game.
    map: ActionMap,
    /// The contexts that are on the stack.
    contexts: ContextStack,
    /// The bindings that are held, by the action and the direction.
    held: BTreeSet<(u16, i8)>,
    /// The actions that went down since the last frame.
    pressed: BTreeSet<u16>,
    /// The actions that came up since the last frame.
    released: BTreeSet<u16>,
}

impl Actions {
    /// A mapper with the actions of the game and no contexts.
    #[must_use]
    pub fn new(map: ActionMap) -> Self {
        Self {
            map,
            contexts: ContextStack::new(),
            held: BTreeSet::new(),
            pressed: BTreeSet::new(),
            released: BTreeSet::new(),
        }
    }

    /// The actions of the game.
    #[must_use]
    pub fn map(&self) -> &ActionMap {
        &self.map
    }

    /// The contexts that are on the stack.
    #[must_use]
    pub fn contexts(&self) -> &ContextStack {
        &self.contexts
    }

    /// Puts a context on the stack.
    pub fn push_context(&mut self, context: Context) {
        self.contexts.push(context);
    }

    /// Takes the context on the top off the stack.
    pub fn pop_context(&mut self) -> Option<Context> {
        self.contexts.pop()
    }

    /// Handles a raw event.
    ///
    /// An event that no context is interested in is ignored, and so is
    /// the auto-repeat of a key: a repeat is not a new press.
    pub fn handle_event(&mut self, event: &RawInputEvent) {
        match event {
            RawInputEvent::Key {
                key,
                pressed,
                repeat,
                ..
            } => {
                if *repeat {
                    return;
                }
                for (action, direction) in self.bindings_for_key(*key) {
                    self.set(&action, direction, *pressed);
                }
            }
            RawInputEvent::MouseButton { button, pressed } => {
                for action in self.bindings_for_mouse(*button) {
                    self.set(&action, 0, *pressed);
                }
            }
            RawInputEvent::MouseMoved { .. } | RawInputEvent::MouseScroll { .. } => {}
        }
    }

    /// The frame of the tick.
    ///
    /// The frame is the same for every tick of the frame, because the
    /// input is sampled once a frame (docs/architecture.md 5.3).
    #[must_use]
    pub fn frame(&self) -> ActionFrame {
        let mut held: Vec<u16> = self.held.iter().map(|(id, _)| *id).collect();
        held.sort_unstable();
        held.dedup();

        // Every action that has an axis is in the frame, even when it is
        // at the middle: an axis that is let go of reads zero, and the
        // simulation should not have to know whether it is there.
        let mut axes: Vec<(u16, i16)> = Vec::new();
        for id in 1..=self.map.len() {
            let id = u16::try_from(id).unwrap_or(u16::MAX);
            let Some(action) = self.map.action(id) else {
                continue;
            };
            if action.kind == ActionKind::Button {
                continue;
            }

            let mut value: i16 = 0;
            for (held_id, direction) in &self.held {
                if *held_id == id && *direction != 0 {
                    value = value.saturating_add(i16::from(*direction));
                }
            }
            let deadzone = action.deadzone;
            let value = if f32::from(value.abs()) <= deadzone {
                0
            } else {
                value.clamp(-1, 1)
            };
            axes.push((id, value));
        }

        ActionFrame {
            pressed: self.pressed.iter().copied().collect(),
            held,
            released: self.released.iter().copied().collect(),
            axes,
        }
    }

    /// Ends the frame.
    ///
    /// The actions that went down and the ones that came up are the
    /// edges of the frame, and the edges are gone after it.
    pub fn end_frame(&mut self) {
        self.pressed.clear();
        self.released.clear();
    }

    /// Whether an action is held.
    #[must_use]
    pub fn is_held(&self, action: &str) -> bool {
        let Some(id) = self.map.id_of(action) else {
            return false;
        };
        self.held.iter().any(|(held, _)| *held == id)
    }

    /// The actions that a key does, in the contexts that see it.
    ///
    /// The action and the direction it moves it in: a direction of zero
    /// is a button.
    fn bindings_for_key(&self, key: Key) -> Vec<(String, i8)> {
        let mut found = Vec::new();
        for context in self.contexts.visible() {
            for binding in &context.bindings {
                match binding {
                    Binding::Key { action, key: bound } if *bound == key => {
                        found.push((action.clone(), 0));
                    }
                    Binding::Axis {
                        action,
                        key: bound,
                        direction,
                    } if *bound == key => found.push((action.clone(), *direction)),
                    Binding::Key { .. } | Binding::Axis { .. } | Binding::Mouse { .. } => {}
                }
            }
        }
        found
    }

    /// The actions that a mouse button does, in the contexts that see it.
    fn bindings_for_mouse(&self, button: MouseButton) -> Vec<String> {
        let mut found = Vec::new();
        for context in self.contexts.visible() {
            for binding in &context.bindings {
                if let Binding::Mouse {
                    action,
                    button: bound,
                } = binding
                    && *bound == button
                {
                    found.push(action.clone());
                }
            }
        }
        found
    }

    /// Holds or lets go of an action.
    fn set(&mut self, action: &str, direction: i8, pressed: bool) {
        let Some(id) = self.map.id_of(action) else {
            // A binding of an action the game does not have is a
            // mistake in the bindings file, and it does nothing.
            return;
        };

        if pressed {
            let was_held = self.held.iter().any(|(held, _)| *held == id);
            self.held.insert((id, direction));
            if !was_held {
                self.pressed.insert(id);
                self.released.remove(&id);
            }
            return;
        }

        self.held.remove(&(id, direction));
        if !self.held.iter().any(|(held, _)| *held == id) {
            self.released.insert(id);
            self.pressed.remove(&id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use gf_platform::events::NamedKey;

    use crate::actions::Action;

    /// A mapper with the actions and the context of a small game.
    fn sample() -> Actions {
        let mut map = ActionMap::new();
        map.add(Action::button("confirm"));
        map.add(Action::axis("move_up"));
        map.add(Action::axis("move_down"));

        let mut actions = Actions::new(map);
        actions.push_context(Context::new(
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
        ));
        actions
    }

    /// A key that goes down.
    fn key(key: NamedKey) -> RawInputEvent {
        RawInputEvent::Key {
            key: Key::Named(key),
            pressed: true,
            repeat: false,
            text: None,
        }
    }

    /// A key that comes up.
    fn key_up(key: NamedKey) -> RawInputEvent {
        RawInputEvent::Key {
            key: Key::Named(key),
            pressed: false,
            repeat: false,
            text: None,
        }
    }

    #[test]
    fn a_key_presses_its_action() {
        let mut actions = sample();
        actions.handle_event(&key(NamedKey::Enter));

        let frame = actions.frame();
        assert_eq!(frame.pressed.len(), 1);
        assert_eq!(frame.held.len(), 1);
        assert_eq!(frame.released.len(), 0);
    }

    #[test]
    fn the_edges_are_gone_after_the_frame() {
        let mut actions = sample();
        actions.handle_event(&key(NamedKey::Enter));
        actions.end_frame();

        let frame = actions.frame();
        assert!(
            frame.pressed.is_empty(),
            "the press was an edge of the frame"
        );
        assert_eq!(frame.held.len(), 1, "but the key is still down");
    }

    #[test]
    fn a_key_that_comes_up_releases_its_action() {
        let mut actions = sample();
        actions.handle_event(&key(NamedKey::Enter));
        actions.end_frame();
        actions.handle_event(&key_up(NamedKey::Enter));

        let frame = actions.frame();
        assert_eq!(frame.released.len(), 1);
        assert_eq!(frame.held.len(), 0);
    }

    #[test]
    fn an_axis_holds_its_value() {
        let mut actions = sample();
        actions.handle_event(&key(NamedKey::ArrowUp));

        let frame = actions.frame();
        assert_eq!(frame.axes.len(), 2, "the game has two axes");
        assert_eq!(frame.axes[0].1, 1, "the axis of move_up");
        assert_eq!(frame.axes[1].1, 0, "the axis of move_down");

        actions.end_frame();
        actions.handle_event(&key_up(NamedKey::ArrowUp));
        let frame = actions.frame();
        assert_eq!(frame.axes[0].1, 0, "the axis is back at the middle");
    }

    #[test]
    fn two_keys_of_the_same_axis_hold_it_between_them() {
        let mut actions = sample();
        actions.handle_event(&key(NamedKey::ArrowUp));
        actions.handle_event(&key(NamedKey::ArrowDown));

        // Both keys drive different actions in this game, so the axes are
        // one each.
        let frame = actions.frame();
        assert_eq!(frame.axes.len(), 2);
        assert_eq!(frame.axes[0].1, 1);
        assert_eq!(frame.axes[1].1, -1);
    }

    #[test]
    fn a_key_that_nobody_bound_does_nothing() {
        let mut actions = sample();
        actions.handle_event(&key(NamedKey::Tab));

        let frame = actions.frame();
        assert_eq!(frame.pressed.len(), 0);
        assert_eq!(frame.held.len(), 0);
    }

    #[test]
    fn the_repeat_of_a_key_is_not_a_new_press() {
        let mut actions = sample();
        actions.handle_event(&RawInputEvent::Key {
            key: Key::Named(NamedKey::Enter),
            pressed: true,
            repeat: true,
            text: None,
        });

        assert_eq!(actions.frame().pressed.len(), 0);
    }

    #[test]
    fn a_context_that_takes_the_events_stops_the_one_below() {
        let mut actions = sample();
        actions.push_context(Context::new(
            "battle",
            vec![Binding::Key {
                action: "confirm".to_owned(),
                key: Key::Named(NamedKey::Enter),
            }],
        ));

        actions.handle_event(&key(NamedKey::Enter));
        let frame = actions.frame();
        assert_eq!(frame.pressed.len(), 1);

        // The action is the same one, so the top context takes it.
        assert!(actions.is_held("confirm"));
    }

    #[test]
    fn the_axis_of_a_deadzone_is_the_middle() {
        let mut map = ActionMap::new();
        map.add(Action {
            name: "move_up".to_owned(),
            kind: crate::actions::ActionKind::Axis1D,
            deadzone: 0.5,
        });
        let mut actions = Actions::new(map);
        actions.push_context(Context::new(
            "gameplay",
            vec![Binding::Axis {
                action: "move_up".to_owned(),
                key: Key::Named(NamedKey::ArrowUp),
                direction: 1,
            }],
        ));

        actions.handle_event(&key(NamedKey::ArrowUp));
        let frame = actions.frame();
        assert_eq!(frame.axes[0].1, 1, "a key is past any deadzone");
    }
}
