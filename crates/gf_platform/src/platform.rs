//! The winit-backed platform: the window, the event loop, and the mapping
//! from winit's events onto the platform's own types.
//!
//! # Why the window is created inside the loop
//!
//! winit 0.30 deprecated `EventLoop::create_window`: a window can only be
//! created from an active event loop. The platform therefore creates it when
//! the application is resumed, which is also what winit recommends
//! (graphics contexts and windows belong after the first `Resumed`).
//!
//! # Threading
//!
//! The event loop and the window must live on the main thread (macOS
//! requires it, docs/architecture.md 5.4), so [`Platform::run`] has to be
//! called from there.

use std::sync::Arc;
use std::time::Instant;

use winit::application::ApplicationHandler;
use winit::event::ElementState;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key as WinitKey, NamedKey as WinitNamedKey};
use winit::window::{Fullscreen, WindowAttributes};

use crate::clock::SystemClock;
use crate::config::{FullscreenMode, PlatformConfig};
use crate::dirs::UserDirs;
use crate::error::Result;
use crate::events::{Key, MouseButton, NamedKey, RawInputEvent, WindowEvent};
use crate::fs::NativeFs;
use crate::gamepad::GamepadPoller;
use crate::input::{DeviceKind, InputState, PlatformInput};
use crate::window::{NativeWindow, PlatformWindow, WindowState};

/// What the event loop should do next.
///
/// This is the platform's own type rather than winit's `ControlFlow`, so
/// applications never depend on a windowing library.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Flow {
    /// Wait for the next event.
    #[default]
    Wait,
    /// Keep running, producing frames.
    Poll,
    /// Quit the loop.
    Exit,
}

/// The platform: a window, a clock, a filesystem and user directories.
pub struct Platform {
    config: PlatformConfig,
    clock: SystemClock,
    fs: NativeFs,
    dirs: Option<UserDirs>,
}

impl Platform {
    /// Creates the platform from a configuration.
    ///
    /// # Errors
    ///
    /// Returns an error when the configuration is not valid.
    pub fn new(config: PlatformConfig) -> Result<Self> {
        config.validate()?;
        let fs = NativeFs::new(&config.app_name);
        let dirs = UserDirs::new(&config.app_name);
        Ok(Self {
            config,
            clock: SystemClock::new(),
            fs,
            dirs,
        })
    }

    /// The configuration in force.
    #[must_use]
    pub const fn config(&self) -> &PlatformConfig {
        &self.config
    }

    /// Runs the event loop until the handler asks to stop.
    ///
    /// The handler is called once per window event. Raw input events are
    /// collected into a buffer instead, and drained once per frame by the
    /// application, which is how the input layer expects them
    /// (docs/architecture.md 12.1).
    ///
    /// # Errors
    ///
    /// Returns an error when the event loop cannot be created or run.
    pub fn run<F>(self, handler: F) -> Result<()>
    where
        F: FnMut(WindowEvent, &mut PlatformContext<'_>) -> Flow,
    {
        let deadline = self.config.exit_after.map(|after| Instant::now() + after);
        let minimise_deadline = self
            .config
            .minimise_after
            .map(|after| Instant::now() + after);
        let restore_deadline = self
            .config
            .restore_after
            .map(|after| Instant::now() + after);
        let resize_deadline = self.config.resize_after.map(|after| Instant::now() + after);

        let event_loop = EventLoop::new()?;
        let mut app = PlatformApp {
            handler,
            window: None,
            state: WindowState::default(),
            input: InputState::default(),
            gamepad: GamepadPoller::new(),
            clock: self.clock,
            fs: self.fs,
            dirs: self.dirs,
            config: self.config,
            deadline,
            minimise_deadline,
            restore_deadline,
            resize_deadline,
            minimised: false,
            redraw_requested: false,
        };

        event_loop.run_app(&mut app)?;
        Ok(())
    }
}

/// The application state that lives inside the event loop.
struct PlatformApp<F> {
    handler: F,
    window: Option<NativeWindow>,
    state: WindowState,
    input: InputState,
    gamepad: GamepadPoller,
    clock: SystemClock,
    fs: NativeFs,
    dirs: Option<UserDirs>,
    config: PlatformConfig,
    deadline: Option<Instant>,
    minimise_deadline: Option<Instant>,
    restore_deadline: Option<Instant>,
    resize_deadline: Option<Instant>,
    /// Whether the platform asked the window to minimise.
    ///
    /// The operating system reports the change a moment later, and until it
    /// does the window has no drawable, so the state is kept here as well.
    minimised: bool,
    redraw_requested: bool,
}

impl<F> ApplicationHandler<()> for PlatformApp<F>
where
    F: FnMut(WindowEvent, &mut PlatformContext<'_>) -> Flow,
{
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none() {
            match create_window(event_loop, &self.config) {
                Ok(native) => {
                    self.state = native.state();
                    self.window = Some(native);
                }
                Err(error) => {
                    tracing::error!("could not create the window: {error}");
                    event_loop.exit();
                }
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: winit::window::WindowId,
        event: winit::event::WindowEvent,
    ) {
        if let Some(raw) = map_input_event(&event) {
            self.input.push(raw);
        }

        let Some(ours) = map_window_event(&event) else {
            return;
        };

        if let Some(native) = self.window.as_mut() {
            native.update_state(&ours);
        }
        if let Some(native) = self.window.as_ref() {
            self.state = native.state();
        }
        if matches!(ours, WindowEvent::Restored) {
            // A restored event also arrives when the window merely becomes
            // visible again, so the window's own state decides whether it
            // really came back.
            let still_minimised = self.window.as_ref().is_some_and(NativeWindow::is_minimized);
            if !still_minimised {
                self.minimised = false;
            }
        }
        // The platform asked for the minimise and the window may not have
        // reported it yet: until it is restored, the state stays minimised.
        if self.minimised {
            self.state.minimized = true;
        }

        if matches!(ours, WindowEvent::RedrawRequested) {
            self.gamepad.poll(&mut self.input);
        }

        let flow = {
            let mut context = PlatformContext {
                window: self.window.as_ref(),
                state: &mut self.state,
                input: &mut self.input,
                clock: &self.clock,
                fs: &self.fs,
                dirs: self.dirs.as_ref(),
                config: &self.config,
                redraw_requested: false,
            };
            let flow = (self.handler)(ours, &mut context);
            self.redraw_requested = context.redraw_requested;
            flow
        };

        match flow {
            Flow::Exit => event_loop.exit(),
            Flow::Poll => event_loop.set_control_flow(ControlFlow::Poll),
            Flow::Wait => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // A smoke run can minimise the window, which is how the path a
        // minimised window takes through the engine is checked.
        if let Some(deadline) = self.minimise_deadline
            && !self.minimised
            && Instant::now() >= deadline
        {
            self.minimised = true;
            self.state.minimized = true;
            if let Some(native) = self.window.as_ref() {
                native.set_minimized(true);
            }
            tracing::info!("window minimised");
            // The smoke run happens once.
            self.minimise_deadline = None;
            // The application learns about the new state from the event
            // stream, so it is given a turn.
            self.redraw_requested = true;
        }

        // And the way back, which is the path a restored window takes
        // through the engine.
        if let Some(deadline) = self.restore_deadline
            && self.minimised
            && Instant::now() >= deadline
        {
            self.minimised = false;
            self.state.minimized = false;
            if let Some(native) = self.window.as_ref() {
                native.set_minimized(false);
            }
            tracing::info!("window restored");
            // The smoke run happens once.
            self.restore_deadline = None;
            // The application learns about the new state from the event
            // stream, so it is given a turn.
            self.redraw_requested = true;
        }

        // And a resize, which is the path a window of another size takes
        // through the engine: the surface is reconfigured, and the layer
        // of cells is made again.
        if let Some(deadline) = self.resize_deadline
            && Instant::now() >= deadline
        {
            if let (Some(native), Some((width, height))) =
                (self.window.as_ref(), self.config.resize_to)
            {
                native.set_size(width, height);
                tracing::info!(width, height, "window resized");
            }
            // The smoke run happens once.
            self.resize_deadline = None;
            // The application learns about the new size from the event
            // stream, so it is given a turn.
            self.redraw_requested = true;
        }

        if self.redraw_requested {
            self.redraw_requested = false;
            if let Some(native) = self.window.as_ref() {
                native.request_redraw();
            }
        }

        // A run with a deadline has to keep ticking, so it polls instead of
        // waiting for events.
        if let Some(deadline) = self.deadline {
            if Instant::now() >= deadline {
                event_loop.exit();
            } else {
                event_loop.set_control_flow(ControlFlow::Poll);
            }
        }
    }
}

/// What an application can do while handling a window event.
pub struct PlatformContext<'a> {
    window: Option<&'a NativeWindow>,
    state: &'a mut WindowState,
    input: &'a mut InputState,
    clock: &'a SystemClock,
    fs: &'a NativeFs,
    dirs: Option<&'a UserDirs>,
    config: &'a PlatformConfig,
    redraw_requested: bool,
}

impl PlatformContext<'_> {
    /// The window, once it exists.
    #[must_use]
    pub const fn window(&self) -> Option<&NativeWindow> {
        self.window
    }

    /// The current window state.
    #[must_use]
    pub const fn state(&self) -> &WindowState {
        self.state
    }

    /// Takes the raw input events collected since the last call.
    pub fn take_input_events(&mut self) -> Vec<RawInputEvent> {
        self.input.take_events()
    }

    /// The device used most recently, if any.
    #[must_use]
    pub fn active_device(&self) -> Option<DeviceKind> {
        self.input.active_device()
    }

    /// The monotonic clock.
    #[must_use]
    pub const fn clock(&self) -> &SystemClock {
        self.clock
    }

    /// Filesystem access.
    #[must_use]
    pub const fn fs(&self) -> &NativeFs {
        self.fs
    }

    /// The user directories, if the platform has them.
    #[must_use]
    pub const fn dirs(&self) -> Option<&UserDirs> {
        self.dirs
    }

    /// The configuration in force.
    #[must_use]
    pub const fn config(&self) -> &PlatformConfig {
        self.config
    }

    /// Asks for a redraw on the next turn.
    pub fn request_redraw(&mut self) {
        self.redraw_requested = true;
    }
}

/// Creates the window described by the configuration.
fn create_window(
    event_loop: &ActiveEventLoop,
    config: &PlatformConfig,
) -> std::result::Result<NativeWindow, winit::error::OsError> {
    let attributes = WindowAttributes::default()
        .with_title(config.title.clone())
        .with_inner_size(winit::dpi::LogicalSize::new(
            f64::from(config.width),
            f64::from(config.height),
        ));

    let window = event_loop.create_window(attributes)?;

    match config.fullscreen {
        FullscreenMode::Windowed => {}
        FullscreenMode::Borderless => {
            window.set_fullscreen(Some(Fullscreen::Borderless(None)));
        }
        FullscreenMode::Exclusive => {
            // Exclusive fullscreen needs a video mode; without one the
            // borderless mode is the closest thing that works.
            match window
                .current_monitor()
                .and_then(|monitor| monitor.video_modes().next())
            {
                Some(mode) => {
                    window.set_fullscreen(Some(Fullscreen::Exclusive(mode)));
                }
                None => {
                    window.set_fullscreen(Some(Fullscreen::Borderless(None)));
                }
            }
        }
    }

    Ok(NativeWindow::new(Arc::new(window)))
}

/// Maps a winit window event onto the platform's own.
fn map_window_event(event: &winit::event::WindowEvent) -> Option<WindowEvent> {
    Some(match event {
        winit::event::WindowEvent::Resized(size) => WindowEvent::Resized {
            width: size.width,
            height: size.height,
        },
        winit::event::WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
            WindowEvent::ScaleFactorChanged {
                scale_factor: *scale_factor,
            }
        }
        winit::event::WindowEvent::Focused(focused) => WindowEvent::Focused { focused: *focused },
        winit::event::WindowEvent::Occluded(occluded) => {
            if *occluded {
                WindowEvent::Minimized
            } else {
                WindowEvent::Restored
            }
        }
        winit::event::WindowEvent::CloseRequested => WindowEvent::CloseRequested,
        winit::event::WindowEvent::RedrawRequested => WindowEvent::RedrawRequested,
        winit::event::WindowEvent::CursorMoved { position, .. } => WindowEvent::CursorMoved {
            x: position.x,
            y: position.y,
        },
        _ => return None,
    })
}

/// Maps a winit window event onto a raw input event, if it carries one.
fn map_input_event(event: &winit::event::WindowEvent) -> Option<RawInputEvent> {
    Some(match event {
        winit::event::WindowEvent::KeyboardInput { event, .. } => RawInputEvent::Key {
            key: map_key(&event.logical_key),
            pressed: matches!(event.state, ElementState::Pressed),
            repeat: event.repeat,
            text: event.text.as_ref().and_then(|text| text.chars().next()),
        },
        winit::event::WindowEvent::MouseInput { state, button, .. } => RawInputEvent::MouseButton {
            button: map_mouse_button(*button),
            pressed: matches!(state, ElementState::Pressed),
        },
        winit::event::WindowEvent::MouseWheel { delta, .. } => RawInputEvent::MouseScroll {
            x: match delta {
                winit::event::MouseScrollDelta::LineDelta(x, _) => f64::from(*x),
                winit::event::MouseScrollDelta::PixelDelta(position) => position.x,
            },
            y: match delta {
                winit::event::MouseScrollDelta::LineDelta(_, y) => f64::from(*y),
                winit::event::MouseScrollDelta::PixelDelta(position) => position.y,
            },
        },
        _ => return None,
    })
}

/// Maps a winit key onto the platform's own.
fn map_key(key: &WinitKey) -> Key {
    match key {
        WinitKey::Character(text) => text.chars().next().map_or(Key::Unmapped, Key::Character),
        WinitKey::Named(named) => map_named_key(*named),
        WinitKey::Dead(_) | WinitKey::Unidentified(_) => Key::Unmapped,
    }
}

/// Maps a winit named key onto the platform's own.
///
/// Only the keys a game binds are named; everything else is [`Key::Unmapped`].
fn map_named_key(key: WinitNamedKey) -> Key {
    let named = match key {
        WinitNamedKey::ArrowLeft => NamedKey::ArrowLeft,
        WinitNamedKey::ArrowRight => NamedKey::ArrowRight,
        WinitNamedKey::ArrowUp => NamedKey::ArrowUp,
        WinitNamedKey::ArrowDown => NamedKey::ArrowDown,
        WinitNamedKey::Enter => NamedKey::Enter,
        WinitNamedKey::Escape => NamedKey::Escape,
        WinitNamedKey::Backspace => NamedKey::Backspace,
        WinitNamedKey::Tab => NamedKey::Tab,
        WinitNamedKey::Space => NamedKey::Space,
        WinitNamedKey::Shift => NamedKey::Shift,
        WinitNamedKey::Control => NamedKey::Control,
        WinitNamedKey::Alt => NamedKey::Alt,
        WinitNamedKey::Super | WinitNamedKey::Meta => NamedKey::Super,
        WinitNamedKey::CapsLock => NamedKey::CapsLock,
        WinitNamedKey::NumLock => NamedKey::NumLock,
        WinitNamedKey::ScrollLock => NamedKey::ScrollLock,
        WinitNamedKey::PrintScreen => NamedKey::PrintScreen,
        WinitNamedKey::Pause => NamedKey::Pause,
        WinitNamedKey::ContextMenu => NamedKey::Menu,
        WinitNamedKey::Delete => NamedKey::Delete,
        WinitNamedKey::Insert => NamedKey::Insert,
        WinitNamedKey::Home => NamedKey::Home,
        WinitNamedKey::End => NamedKey::End,
        WinitNamedKey::PageUp => NamedKey::PageUp,
        WinitNamedKey::PageDown => NamedKey::PageDown,
        WinitNamedKey::F1 => NamedKey::Function(1),
        WinitNamedKey::F2 => NamedKey::Function(2),
        WinitNamedKey::F3 => NamedKey::Function(3),
        WinitNamedKey::F4 => NamedKey::Function(4),
        WinitNamedKey::F5 => NamedKey::Function(5),
        WinitNamedKey::F6 => NamedKey::Function(6),
        WinitNamedKey::F7 => NamedKey::Function(7),
        WinitNamedKey::F8 => NamedKey::Function(8),
        WinitNamedKey::F9 => NamedKey::Function(9),
        WinitNamedKey::F10 => NamedKey::Function(10),
        WinitNamedKey::F11 => NamedKey::Function(11),
        WinitNamedKey::F12 => NamedKey::Function(12),
        _ => return Key::Unmapped,
    };
    Key::Named(named)
}

/// Maps a winit mouse button onto the platform's own.
fn map_mouse_button(button: winit::event::MouseButton) -> MouseButton {
    match button {
        winit::event::MouseButton::Left => MouseButton::Left,
        winit::event::MouseButton::Right => MouseButton::Right,
        winit::event::MouseButton::Middle => MouseButton::Middle,
        winit::event::MouseButton::Back => MouseButton::Back,
        winit::event::MouseButton::Forward => MouseButton::Forward,
        winit::event::MouseButton::Other(id) => MouseButton::Other(id),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::keyboard::NamedKey as WinitNamed;

    #[test]
    fn named_keys_map_onto_the_playable_set() {
        assert_eq!(
            map_key(&WinitKey::Named(WinitNamed::ArrowLeft)),
            Key::Named(NamedKey::ArrowLeft)
        );
        assert_eq!(
            map_key(&WinitKey::Named(WinitNamed::Escape)),
            Key::Named(NamedKey::Escape)
        );
        assert_eq!(
            map_key(&WinitKey::Named(WinitNamed::F12)),
            Key::Named(NamedKey::Function(12))
        );
    }

    #[test]
    fn keys_outside_the_playable_set_are_unmapped() {
        assert_eq!(map_key(&WinitKey::Named(WinitNamed::F35)), Key::Unmapped);
        assert_eq!(
            map_key(&WinitKey::Named(WinitNamed::BrowserSearch)),
            Key::Unmapped
        );
    }

    #[test]
    fn characters_map_to_their_first_character() {
        assert_eq!(
            map_key(&WinitKey::Character("a".into())),
            Key::Character('a')
        );
        assert_eq!(map_key(&WinitKey::Character("".into())), Key::Unmapped);
    }

    #[test]
    fn mouse_buttons_map() {
        assert_eq!(
            map_mouse_button(winit::event::MouseButton::Left),
            MouseButton::Left
        );
        assert_eq!(
            map_mouse_button(winit::event::MouseButton::Other(7)),
            MouseButton::Other(7)
        );
    }
}
