//! Raw input devices.
//!
//! The platform collects raw events; turning them into actions is the input
//! layer's job (docs/architecture.md 12.1).

use crate::events::RawInputEvent;

/// Which device produced the most recent input.
///
/// The active device decides which prompts the UI shows, so a game never
/// displays keyboard and gamepad hints at the same time
/// (docs/architecture.md 10.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeviceKind {
    /// The keyboard.
    Keyboard,
    /// The mouse.
    Mouse,
    /// A gamepad / controller.
    Gamepad,
}

/// A source of raw input events.
pub trait PlatformInput {
    /// Takes the events collected since the last call.
    fn take_events(&mut self) -> Vec<RawInputEvent>;

    /// The device used most recently, if any.
    fn active_device(&self) -> Option<DeviceKind>;
}

/// Collects raw input events and remembers the active device.
///
/// The buffer is drained once per frame by the input layer, which turns the
/// events into actions (docs/architecture.md 12.1).
#[derive(Clone, Debug, Default)]
pub struct InputState {
    events: Vec<RawInputEvent>,
    active: Option<DeviceKind>,
}

impl InputState {
    /// Records an event.
    pub fn push(&mut self, event: RawInputEvent) {
        if let Some(device) = event.device() {
            self.active = Some(device);
        }
        self.events.push(event);
    }

    /// The number of events waiting to be read.
    #[must_use]
    pub fn len(&self) -> usize {
        self.events.len()
    }

    /// Whether no events are waiting.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }
}

impl PlatformInput for InputState {
    fn take_events(&mut self) -> Vec<RawInputEvent> {
        std::mem::take(&mut self.events)
    }

    fn active_device(&self) -> Option<DeviceKind> {
        self.active
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::Key;

    #[test]
    fn events_are_returned_once() {
        let mut state = InputState::default();
        state.push(RawInputEvent::Key {
            key: Key::Character('a'),
            pressed: true,
            repeat: false,
            text: Some('a'),
        });
        assert_eq!(state.len(), 1);
        assert_eq!(state.take_events().len(), 1);
        assert!(state.is_empty());
        assert_eq!(state.take_events().len(), 0);
    }

    #[test]
    fn the_last_device_used_wins() {
        let mut state = InputState::default();
        assert_eq!(state.active_device(), None);
        state.push(RawInputEvent::Key {
            key: Key::Character('a'),
            pressed: true,
            repeat: false,
            text: Some('a'),
        });
        assert_eq!(state.active_device(), Some(DeviceKind::Keyboard));
        state.push(RawInputEvent::MouseMoved { x: 0.0, y: 0.0 });
        assert_eq!(state.active_device(), Some(DeviceKind::Mouse));
    }
}
