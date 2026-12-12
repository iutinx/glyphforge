//! The input of a tick.
//!
//! Everything that comes from outside the simulation goes through
//! [`SimInput`], so that a replay is exact: the raw events of the window
//! are never recorded, only what they mean (docs/architecture.md 6.3,
//! 12.1).

use gf_core::time::Tick;
use serde::{Deserialize, Serialize};

/// What the player did in one tick.
///
/// The actions are numbers: the layer above (`gf_input`) holds the names
/// and the bindings, and the simulation only sees the numbers, so that
/// the same input means the same thing on every machine and in every
/// replay.
///
/// The lists are in order, so that two frames that mean the same thing
/// are the same frame.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionFrame {
    /// The actions that went down in this tick.
    pub pressed: Vec<u16>,
    /// The actions that are held.
    pub held: Vec<u16>,
    /// The actions that came up in this tick.
    pub released: Vec<u16>,
    /// The axes, in the order of the action.
    pub axes: Vec<(u16, i16)>,
}

impl ActionFrame {
    /// A frame with nothing in it.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether an action went down in this tick.
    #[must_use]
    pub fn is_pressed(&self, action: u16) -> bool {
        self.pressed.contains(&action)
    }

    /// Whether an action is held.
    #[must_use]
    pub fn is_held(&self, action: u16) -> bool {
        self.held.contains(&action)
    }

    /// Whether an action came up in this tick.
    #[must_use]
    pub fn is_released(&self, action: u16) -> bool {
        self.released.contains(&action)
    }

    /// The value of an axis, or zero when it is not there.
    #[must_use]
    pub fn axis(&self, action: u16) -> i16 {
        self.axes
            .iter()
            .find(|(id, _)| *id == action)
            .map_or(0, |(_, value)| *value)
    }

    /// The value of an axis, in whole numbers.
    ///
    /// The axes of the player come in as fractions, and a replay has to
    /// hold the same numbers every time, so the value is quantized before
    /// it enters the simulation (docs/architecture.md 6.3).
    #[must_use]
    pub fn quantize(value: f32) -> i16 {
        let value = value.clamp(-1.0, 1.0);
        let scaled = (value * f32::from(i16::MAX)).round();
        // The value is whole and in the range of the type, so the cast is
        // exact.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        {
            scaled as i16
        }
    }

    /// Whether the frame is the same as another.
    ///
    /// The order of the lists does not matter: two frames that mean the
    /// same thing are the same frame, whatever order the actions came
    /// in.
    #[must_use]
    pub fn is_same_as(&self, other: &Self) -> bool {
        let mut pressed = self.pressed.clone();
        let mut other_pressed = other.pressed.clone();
        pressed.sort_unstable();
        other_pressed.sort_unstable();

        let mut held = self.held.clone();
        let mut other_held = other.held.clone();
        held.sort_unstable();
        other_held.sort_unstable();

        let mut released = self.released.clone();
        let mut other_released = other.released.clone();
        released.sort_unstable();
        other_released.sort_unstable();

        let mut axes = self.axes.clone();
        let mut other_axes = other.axes.clone();
        axes.sort_unstable();
        other_axes.sort_unstable();

        pressed == other_pressed
            && held == other_held
            && released == other_released
            && axes == other_axes
    }
}

/// A command from outside the simulation.
///
/// The interface and the editor send commands, and the simulation applies
/// them at the start of the next tick, where they are recorded in the
/// replay (docs/architecture.md 5.5).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimCommand {
    /// The name of the command.
    pub name: String,
    /// What the command says, in the bytes the game reads.
    pub payload: Vec<u8>,
}

impl SimCommand {
    /// A command with a name and nothing else.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            payload: Vec::new(),
        }
    }

    /// A command with a name and a payload.
    #[must_use]
    pub fn with_payload(name: impl Into<String>, payload: Vec<u8>) -> Self {
        Self {
            name: name.into(),
            payload,
        }
    }
}

/// The input of one tick.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimInput {
    /// The tick the input is for.
    pub tick: Tick,
    /// What the player did.
    pub actions: ActionFrame,
    /// The commands that come from outside the simulation.
    pub commands: Vec<SimCommand>,
}

impl SimInput {
    /// The input of a tick, with nothing in it.
    #[must_use]
    pub fn new(tick: Tick) -> Self {
        Self {
            tick,
            actions: ActionFrame::new(),
            commands: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_says_what_was_done() {
        let frame = ActionFrame {
            pressed: vec![3],
            held: vec![3, 7],
            released: vec![9],
            axes: vec![(1, -100)],
        };

        assert!(frame.is_pressed(3));
        assert!(!frame.is_pressed(7));
        assert!(frame.is_held(7));
        assert!(frame.is_released(9));
        assert_eq!(frame.axis(1), -100);
        assert_eq!(frame.axis(2), 0, "the axis is not there");
    }

    #[test]
    fn an_axis_is_whole() {
        assert_eq!(ActionFrame::quantize(0.0), 0);
        assert_eq!(ActionFrame::quantize(1.0), i16::MAX);
        assert_eq!(ActionFrame::quantize(-1.0), -i16::MAX);
        assert_eq!(ActionFrame::quantize(0.5), 16384);
        assert_eq!(ActionFrame::quantize(2.0), i16::MAX, "it is clamped");
        assert_eq!(ActionFrame::quantize(-2.0), -i16::MAX, "it is clamped");
    }

    #[test]
    fn two_frames_that_mean_the_same_thing_are_the_same_frame() {
        let one = ActionFrame {
            pressed: vec![1, 2],
            held: vec![3],
            released: vec![],
            axes: vec![(4, 10), (5, 20)],
        };
        let other = ActionFrame {
            pressed: vec![2, 1],
            held: vec![3],
            released: vec![],
            axes: vec![(5, 20), (4, 10)],
        };

        assert!(one.is_same_as(&other));
        assert_ne!(one, other, "the order is not the same frame");
    }

    #[test]
    fn an_input_carries_its_tick() {
        let input = SimInput::new(Tick::new(7));
        assert_eq!(input.tick.as_u64(), 7);
        assert_eq!(input.actions.pressed.len(), 0);
        assert_eq!(input.commands.len(), 0);
    }

    #[test]
    fn a_command_has_a_name_and_a_payload() {
        let command = SimCommand::with_payload("spawn", vec![1, 2, 3]);
        assert_eq!(command.name, "spawn");
        assert_eq!(command.payload, vec![1, 2, 3]);

        let plain = SimCommand::new("pause");
        assert_eq!(plain.payload.len(), 0);
    }

    #[test]
    fn the_input_is_serialisable() {
        // The replay is written in these types, so they have to survive
        // the round trip.
        let input = SimInput {
            tick: Tick::new(3),
            actions: ActionFrame {
                pressed: vec![1],
                held: vec![1, 2],
                released: vec![],
                axes: vec![(3, -5)],
            },
            commands: vec![SimCommand::new("pause")],
        };

        let text = ron::to_string(&input).expect("the input is written");
        let read: SimInput = ron::from_str(&text).expect("the input is read");
        assert_eq!(input, read);
    }
}
