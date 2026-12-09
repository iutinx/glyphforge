//! The actions of the player.
//!
//! An action is a thing the player can do — "move up", "confirm" — and
//! the game asks for it by name. The input layer holds the names and the
//! numbers, and the simulation only sees the numbers, so that a replay
//! means the same thing on every machine (docs/architecture.md 12.1,
//! 6.3).

use serde::{Deserialize, Serialize};

/// What kind of thing an action is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActionKind {
    /// A button: down or up.
    #[default]
    Button,
    /// An axis with one value, from -1 to 1.
    Axis1D,
    /// An axis with two values.
    Axis2D,
}

/// An action: a thing the player can do.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Action {
    /// The name of the action, as the game knows it.
    pub name: String,
    /// The kind of the action.
    pub kind: ActionKind,
    /// How far an axis has to move before it counts, out of one.
    ///
    /// A stick that is not quite at its resting place should not move
    /// the player.
    pub deadzone: f32,
}

impl Action {
    /// A button.
    #[must_use]
    pub fn button(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            kind: ActionKind::Button,
            deadzone: 0.0,
        }
    }

    /// An axis with one value.
    #[must_use]
    pub fn axis(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            kind: ActionKind::Axis1D,
            deadzone: 0.0,
        }
    }
}

/// The map of the actions: the names and the numbers.
///
/// The number of an action is its place in the list, so the numbers are
/// small and the same in every run of the same bindings.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ActionMap {
    /// The actions, in order.
    pub actions: Vec<Action>,
}

impl ActionMap {
    /// A map with no actions.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds an action and gives its number.
    ///
    /// An action that is already there keeps its number.
    pub fn add(&mut self, action: Action) -> u16 {
        if let Some(id) = self.id_of(&action.name) {
            return id;
        }
        self.actions.push(action);
        let id = self.actions.len();
        u16::try_from(id).unwrap_or(u16::MAX)
    }

    /// The number of an action, by its name.
    #[must_use]
    pub fn id_of(&self, name: &str) -> Option<u16> {
        self.actions
            .iter()
            .position(|action| action.name == name)
            .and_then(|id| u16::try_from(id + 1).ok())
    }

    /// The action of a number.
    #[must_use]
    pub fn action(&self, id: u16) -> Option<&Action> {
        let index = usize::from(id).checked_sub(1)?;
        self.actions.get(index)
    }

    /// The name of the action of a number.
    #[must_use]
    pub fn name_of(&self, id: u16) -> Option<&str> {
        self.action(id).map(|action| action.name.as_str())
    }

    /// How many actions there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.actions.len()
    }

    /// Whether there are no actions.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.actions.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_action_gets_a_number_and_keeps_it() {
        let mut map = ActionMap::new();
        assert!(map.is_empty());

        let one = map.add(Action::button("confirm"));
        let other = map.add(Action::axis("move_up"));

        assert_ne!(one, other);
        assert_eq!(map.id_of("confirm"), Some(one));
        assert_eq!(map.id_of("move_up"), Some(other));
        assert_eq!(map.id_of("nothing"), None);
        assert_eq!(map.len(), 2);
    }

    #[test]
    fn an_action_that_is_added_twice_keeps_its_number() {
        let mut map = ActionMap::new();
        let one = map.add(Action::button("confirm"));
        let again = map.add(Action::button("confirm"));

        assert_eq!(one, again);
        assert_eq!(map.len(), 1);
    }

    #[test]
    fn the_action_of_a_number_is_found() {
        let mut map = ActionMap::new();
        let id = map.add(Action::button("confirm"));

        assert_eq!(map.name_of(id), Some("confirm"));
        assert_eq!(
            map.action(id).map(|action| action.kind),
            Some(ActionKind::Button)
        );
        assert!(map.action(99).is_none());
        assert!(map.name_of(0).is_none(), "there is no action zero");
    }

    #[test]
    fn an_axis_is_an_axis() {
        let action = Action::axis("move_up");
        assert_eq!(action.kind, ActionKind::Axis1D);
        assert_eq!(action.deadzone, 0.0);
    }
}
