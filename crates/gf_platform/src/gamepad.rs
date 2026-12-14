//! Gamepad polling via [`gilrs`].
//!
//! Polls connected controllers on the main thread and translates `gilrs`
//! events into [`RawInputEvent`]s (docs/architecture.md 12.1). If the
//! platform has no gamepad subsystem or initialization fails (for example
//! in a headless CI environment), [`GamepadPoller`] degrades to a no-op
//! after logging a single warning.

use gilrs::{Axis, Button, Event, EventType, Gilrs};

use crate::events::{GamepadAxis, GamepadButton, RawInputEvent};
use crate::input::InputState;

/// Polls physical gamepads and pushes [`RawInputEvent`]s into [`InputState`].
pub struct GamepadPoller {
    gilrs: Option<Gilrs>,
}

impl std::fmt::Debug for GamepadPoller {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GamepadPoller")
            .field("active", &self.gilrs.is_some())
            .finish()
    }
}

impl Default for GamepadPoller {
    fn default() -> Self {
        Self::new()
    }
}

impl GamepadPoller {
    /// Creates a new gamepad poller, failing soft if `gilrs` cannot initialize.
    #[must_use]
    pub fn new() -> Self {
        match Gilrs::new() {
            Ok(gilrs) => {
                tracing::debug!(
                    gamepads = gilrs.gamepads().count(),
                    "gamepad subsystem initialized"
                );
                Self { gilrs: Some(gilrs) }
            }
            Err(error) => {
                tracing::warn!("gamepad subsystem unavailable (continuing without): {error}");
                Self { gilrs: None }
            }
        }
    }

    /// Creates a disabled poller for headless tests.
    #[must_use]
    pub const fn disabled() -> Self {
        Self { gilrs: None }
    }

    /// Returns whether the underlying `gilrs` context is active.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.gilrs.is_some()
    }

    /// Drains pending gamepad events into `input`.
    pub fn poll(&mut self, input: &mut InputState) {
        let Some(gilrs) = self.gilrs.as_mut() else {
            return;
        };

        while let Some(event) = gilrs.next_event() {
            if let Some(raw) = translate_event(&event) {
                input.push(raw);
            }
        }
    }
}

/// Translates a `gilrs::Event` into a [`RawInputEvent`], if applicable.
fn translate_event(event: &Event) -> Option<RawInputEvent> {
    let id = u32::try_from(usize::from(event.id)).unwrap_or(u32::MAX);
    match event.event {
        EventType::ButtonPressed(button, _) => {
            map_button(button).map(|button| RawInputEvent::GamepadButton {
                id,
                button,
                pressed: true,
            })
        }
        EventType::ButtonReleased(button, _) => {
            map_button(button).map(|button| RawInputEvent::GamepadButton {
                id,
                button,
                pressed: false,
            })
        }
        EventType::ButtonChanged(button, value, _) => {
            map_trigger_button(button).map(|axis| RawInputEvent::GamepadAxis {
                id,
                axis,
                value: value.clamp(0.0, 1.0),
            })
        }
        EventType::AxisChanged(axis, value, _) => {
            map_axis(axis).map(|axis| RawInputEvent::GamepadAxis {
                id,
                axis,
                value: clamp_axis_value(axis, value),
            })
        }
        EventType::Connected => {
            tracing::info!(gamepad_id = id, "gamepad connected");
            None
        }
        EventType::Disconnected => {
            tracing::info!(gamepad_id = id, "gamepad disconnected");
            None
        }
        _ => None,
    }
}

/// Maps a `gilrs::Button` onto a [`GamepadButton`].
#[must_use]
pub const fn map_button(button: Button) -> Option<GamepadButton> {
    match button {
        Button::South => Some(GamepadButton::South),
        Button::East => Some(GamepadButton::East),
        Button::West => Some(GamepadButton::West),
        Button::North => Some(GamepadButton::North),
        Button::DPadUp => Some(GamepadButton::DPadUp),
        Button::DPadDown => Some(GamepadButton::DPadDown),
        Button::DPadLeft => Some(GamepadButton::DPadLeft),
        Button::DPadRight => Some(GamepadButton::DPadRight),
        Button::LeftTrigger => Some(GamepadButton::LeftBumper),
        Button::RightTrigger => Some(GamepadButton::RightBumper),
        Button::Start => Some(GamepadButton::Start),
        Button::Select => Some(GamepadButton::Select),
        Button::LeftThumb => Some(GamepadButton::LeftStick),
        Button::RightThumb => Some(GamepadButton::RightStick),
        _ => None,
    }
}

/// Maps analog trigger buttons (`LeftTrigger2` / `RightTrigger2`) onto [`GamepadAxis`].
#[must_use]
pub const fn map_trigger_button(button: Button) -> Option<GamepadAxis> {
    match button {
        Button::LeftTrigger2 => Some(GamepadAxis::LeftTrigger),
        Button::RightTrigger2 => Some(GamepadAxis::RightTrigger),
        _ => None,
    }
}

/// Maps a `gilrs::Axis` onto a [`GamepadAxis`].
#[must_use]
pub const fn map_axis(axis: Axis) -> Option<GamepadAxis> {
    match axis {
        Axis::LeftStickX => Some(GamepadAxis::LeftX),
        Axis::LeftStickY => Some(GamepadAxis::LeftY),
        Axis::RightStickX => Some(GamepadAxis::RightX),
        Axis::RightStickY => Some(GamepadAxis::RightY),
        Axis::LeftZ => Some(GamepadAxis::LeftTrigger),
        Axis::RightZ => Some(GamepadAxis::RightTrigger),
        _ => None,
    }
}

fn clamp_axis_value(axis: GamepadAxis, value: f32) -> f32 {
    if !value.is_finite() {
        return 0.0;
    }
    match axis {
        GamepadAxis::LeftTrigger | GamepadAxis::RightTrigger => value.clamp(0.0, 1.0),
        GamepadAxis::LeftX | GamepadAxis::LeftY | GamepadAxis::RightX | GamepadAxis::RightY => {
            value.clamp(-1.0, 1.0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_standard_gamepad_buttons() {
        assert_eq!(map_button(Button::South), Some(GamepadButton::South));
        assert_eq!(map_button(Button::East), Some(GamepadButton::East));
        assert_eq!(map_button(Button::West), Some(GamepadButton::West));
        assert_eq!(map_button(Button::North), Some(GamepadButton::North));
        assert_eq!(map_button(Button::DPadUp), Some(GamepadButton::DPadUp));
        assert_eq!(map_button(Button::DPadDown), Some(GamepadButton::DPadDown));
        assert_eq!(map_button(Button::DPadLeft), Some(GamepadButton::DPadLeft));
        assert_eq!(
            map_button(Button::DPadRight),
            Some(GamepadButton::DPadRight)
        );
        assert_eq!(
            map_button(Button::LeftTrigger),
            Some(GamepadButton::LeftBumper)
        );
        assert_eq!(
            map_button(Button::RightTrigger),
            Some(GamepadButton::RightBumper)
        );
        assert_eq!(map_button(Button::Start), Some(GamepadButton::Start));
        assert_eq!(map_button(Button::Select), Some(GamepadButton::Select));
        assert_eq!(
            map_button(Button::LeftThumb),
            Some(GamepadButton::LeftStick)
        );
        assert_eq!(
            map_button(Button::RightThumb),
            Some(GamepadButton::RightStick)
        );
    }

    #[test]
    fn maps_axes_and_triggers_within_bounds() {
        assert_eq!(map_axis(Axis::LeftStickX), Some(GamepadAxis::LeftX));
        assert_eq!(map_axis(Axis::LeftStickY), Some(GamepadAxis::LeftY));
        assert_eq!(map_axis(Axis::RightStickX), Some(GamepadAxis::RightX));
        assert_eq!(map_axis(Axis::RightStickY), Some(GamepadAxis::RightY));
        assert_eq!(map_axis(Axis::LeftZ), Some(GamepadAxis::LeftTrigger));
        assert_eq!(map_axis(Axis::RightZ), Some(GamepadAxis::RightTrigger));
        assert_eq!(
            map_trigger_button(Button::LeftTrigger2),
            Some(GamepadAxis::LeftTrigger)
        );
        assert_eq!(
            map_trigger_button(Button::RightTrigger2),
            Some(GamepadAxis::RightTrigger)
        );

        assert!((clamp_axis_value(GamepadAxis::LeftX, 2.5) - 1.0).abs() < f32::EPSILON);
        assert!((clamp_axis_value(GamepadAxis::LeftX, -2.5) + 1.0).abs() < f32::EPSILON);
        assert!((clamp_axis_value(GamepadAxis::LeftTrigger, -0.2)).abs() < f32::EPSILON);
        assert!((clamp_axis_value(GamepadAxis::LeftTrigger, f32::NAN)).abs() < f32::EPSILON);
    }

    #[test]
    fn disabled_poller_is_noop() {
        let mut poller = GamepadPoller::disabled();
        assert!(!poller.is_active());
        let mut input = InputState::default();
        poller.poll(&mut input);
        assert!(input.is_empty());
    }
}
