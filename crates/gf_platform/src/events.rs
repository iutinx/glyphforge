//! Platform events: what the window and the input devices report.
//!
//! These types are the platform layer's own, not winit's, so that higher
//! layers never depend on a windowing library (docs/architecture.md 4.3).
//! Mapping from winit to these types happens in
//! [`platform`](crate::platform).

use serde::{Deserialize, Serialize};

/// A key, identified by what it means rather than where it sits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Key {
    /// A printable character.
    Character(char),
    /// A named key.
    Named(NamedKey),
    /// A key this layer does not name.
    ///
    /// Games bind the keys below; anything else arrives here and is ignored.
    Unmapped,
}

/// The named keys a game can bind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NamedKey {
    /// Left arrow.
    ArrowLeft,
    /// Right arrow.
    ArrowRight,
    /// Up arrow.
    ArrowUp,
    /// Down arrow.
    ArrowDown,
    /// Enter or return.
    Enter,
    /// Escape.
    Escape,
    /// Backspace.
    Backspace,
    /// Tab.
    Tab,
    /// Space bar.
    Space,
    /// Either shift key.
    Shift,
    /// Either control key.
    Control,
    /// Either alt or option key.
    Alt,
    /// The command or windows key.
    Super,
    /// Caps lock.
    CapsLock,
    /// Num lock.
    NumLock,
    /// Scroll lock.
    ScrollLock,
    /// Print screen.
    PrintScreen,
    /// Pause.
    Pause,
    /// The context menu key.
    Menu,
    /// Delete.
    Delete,
    /// Insert.
    Insert,
    /// Home.
    Home,
    /// End.
    End,
    /// Page up.
    PageUp,
    /// Page down.
    PageDown,
    /// A function key, `F1` through `F24`.
    Function(u8),
}

/// A mouse button.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MouseButton {
    /// The primary button.
    Left,
    /// The secondary button.
    Right,
    /// The wheel button.
    Middle,
    /// The fourth button.
    Back,
    /// The fifth button.
    Forward,
    /// Any other button, by platform index.
    Other(u16),
}

/// A gamepad button.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum GamepadButton {
    /// Bottom face button (A / Cross).
    South,
    /// Right face button (B / Circle).
    East,
    /// Left face button (X / Square).
    West,
    /// Top face button (Y / Triangle).
    North,
    /// D-pad up.
    DPadUp,
    /// D-pad down.
    DPadDown,
    /// D-pad left.
    DPadLeft,
    /// D-pad right.
    DPadRight,
    /// Left shoulder bumper.
    LeftBumper,
    /// Right shoulder bumper.
    RightBumper,
    /// Start / Menu button.
    Start,
    /// Select / View / Back button.
    Select,
    /// Left stick click.
    LeftStick,
    /// Right stick click.
    RightStick,
}

/// A gamepad analog axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum GamepadAxis {
    /// Left stick horizontal (`-1.0..=1.0`).
    LeftX,
    /// Left stick vertical (`-1.0..=1.0`).
    LeftY,
    /// Right stick horizontal (`-1.0..=1.0`).
    RightX,
    /// Right stick vertical (`-1.0..=1.0`).
    RightY,
    /// Left analog trigger (`0.0..=1.0`).
    LeftTrigger,
    /// Right analog trigger (`0.0..=1.0`).
    RightTrigger,
}

/// A raw input event, before any action mapping.
#[derive(Clone, Debug, PartialEq)]
pub enum RawInputEvent {
    /// A key was pressed or released.
    Key {
        /// The key, by meaning.
        key: Key,
        /// Whether the key went down.
        pressed: bool,
        /// Whether this is an auto-repeat.
        repeat: bool,
        /// The text the key produced, if any.
        ///
        /// This is the path for typing; `key` is the path for binding.
        text: Option<char>,
    },
    /// A mouse button was pressed or released.
    MouseButton {
        /// The button.
        button: MouseButton,
        /// Whether the button went down.
        pressed: bool,
    },
    /// The mouse moved, in physical pixels from the top left.
    MouseMoved {
        /// Horizontal position.
        x: f64,
        /// Vertical position.
        y: f64,
    },
    /// The mouse wheel or trackpad scrolled, in physical pixels.
    MouseScroll {
        /// Horizontal scroll.
        x: f64,
        /// Vertical scroll.
        y: f64,
    },
    /// A gamepad button was pressed or released.
    GamepadButton {
        /// The controller index.
        id: u32,
        /// The button.
        button: GamepadButton,
        /// Whether the button went down.
        pressed: bool,
    },
    /// A gamepad analog axis moved.
    GamepadAxis {
        /// The controller index.
        id: u32,
        /// The axis.
        axis: GamepadAxis,
        /// Normalized axis value in `-1.0..=1.0` (or `0.0..=1.0` for triggers).
        value: f32,
    },
}

impl RawInputEvent {
    /// Which device produced this event.
    #[must_use]
    pub const fn device(&self) -> Option<crate::input::DeviceKind> {
        match self {
            Self::Key { .. } => Some(crate::input::DeviceKind::Keyboard),
            Self::MouseButton { .. } | Self::MouseMoved { .. } | Self::MouseScroll { .. } => {
                Some(crate::input::DeviceKind::Mouse)
            }
            Self::GamepadButton { .. } | Self::GamepadAxis { .. } => {
                Some(crate::input::DeviceKind::Gamepad)
            }
        }
    }
}

/// A change to the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WindowEvent {
    /// The window was resized, in physical pixels.
    Resized {
        /// New width.
        width: u32,
        /// New height.
        height: u32,
    },
    /// The display scale factor changed.
    ///
    /// This is the DPI change: on a Retina display the scale factor is 2.0,
    /// and moving the window to another monitor can change it again.
    ScaleFactorChanged {
        /// The new scale factor.
        scale_factor: f64,
    },
    /// The window gained or lost focus.
    Focused {
        /// `true` when the window gained focus.
        focused: bool,
    },
    /// The window was minimised.
    Minimized,
    /// The window was restored from minimised.
    Restored,
    /// The window was occluded, for example by another window on top.
    Occluded,
    /// The user asked to close the window.
    CloseRequested,
    /// The window should be redrawn.
    RedrawRequested,
    /// The cursor moved, in physical pixels from the top left.
    CursorMoved {
        /// Horizontal position.
        x: f64,
        /// Vertical position.
        y: f64,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::input::DeviceKind;

    #[test]
    fn key_events_come_from_the_keyboard() {
        let event = RawInputEvent::Key {
            key: Key::Character('a'),
            pressed: true,
            repeat: false,
            text: Some('a'),
        };
        assert_eq!(event.device(), Some(DeviceKind::Keyboard));
    }

    #[test]
    fn mouse_events_come_from_the_mouse() {
        let event = RawInputEvent::MouseMoved { x: 1.0, y: 2.0 };
        assert_eq!(event.device(), Some(DeviceKind::Mouse));
    }

    #[test]
    fn named_keys_are_distinct() {
        assert_ne!(
            Key::Named(NamedKey::ArrowLeft),
            Key::Named(NamedKey::ArrowRight)
        );
        assert_ne!(
            Key::Named(NamedKey::Function(1)),
            Key::Named(NamedKey::Function(2))
        );
    }
}
