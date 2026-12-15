//! The window handle and its state.

use std::sync::Arc;

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};
use winit::window::Fullscreen;

use crate::events::WindowEvent;

/// The native window handle.
///
/// This is the platform's own type rather than a winit one, so that the
/// window crosses the layer boundary without dragging a windowing library
/// along (docs/architecture.md 4.3). It implements the `raw-window-handle`
/// traits, which is all a GPU library needs to make a surface.
///
/// `gf_gpu` owns the GPU library and therefore performs the conversion to a
/// surface target; this crate never mentions the GPU.
#[derive(Clone, Debug)]
pub struct NativeWindowHandle {
    window: Arc<winit::window::Window>,
}

impl NativeWindowHandle {
    /// Wraps a winit window.
    fn new(window: Arc<winit::window::Window>) -> Self {
        Self { window }
    }
}

impl HasWindowHandle for NativeWindowHandle {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        self.window.window_handle()
    }
}

impl HasDisplayHandle for NativeWindowHandle {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        self.window.display_handle()
    }
}

/// What the window currently looks like.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowState {
    /// Inner size in physical pixels.
    pub size: (u32, u32),
    /// Logical pixels per physical pixel.
    pub scale_factor: f64,
    /// Whether the window has keyboard focus.
    pub focused: bool,
    /// Whether the window is minimised.
    pub minimized: bool,
}

impl Default for WindowState {
    fn default() -> Self {
        Self {
            size: (0, 0),
            scale_factor: 1.0,
            focused: false,
            minimized: false,
        }
    }
}

impl WindowState {
    /// The inner width in physical pixels.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.size.0
    }

    /// The inner height in physical pixels.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.size.1
    }

    /// The inner size in logical pixels, for layout that is not pixel art.
    #[must_use]
    pub fn logical_size(&self) -> (f64, f64) {
        (
            f64::from(self.size.0) / self.scale_factor,
            f64::from(self.size.1) / self.scale_factor,
        )
    }
}

/// Access to the window, behind a trait so headless runs can stand in.
pub trait PlatformWindow {
    /// The current window state.
    fn state(&self) -> WindowState;

    /// The native handle, for creating a GPU surface.
    fn handle(&self) -> Option<NativeWindowHandle>;

    /// Asks for a redraw.
    fn request_redraw(&self);

    /// Minimises or restores the window.
    fn set_minimized(&self, minimized: bool);

    /// Asks for the window to be a size of its own.
    ///
    /// The size is in logical pixels, so a screen that draws twice as many
    /// pixels has a window that is half as many logical pixels wide.
    fn set_size(&self, width: u32, height: u32);

    /// Whether the window is minimised right now.
    ///
    /// The window knows better than the event stream: the occlusion events
    /// are not always in step with the window's own state.
    fn is_minimized(&self) -> bool;

    /// Puts the window into a fullscreen mode, or back into a window.
    ///
    /// Exclusive fullscreen needs a video mode of the current monitor; when
    /// none is available, the borderless mode is the closest thing that
    /// works (the same fallback window creation takes).
    fn set_fullscreen(&self, mode: crate::config::FullscreenMode);
}

/// The live window.
///
/// The winit type stays inside this struct: everything above the platform
/// layer sees only the handle and the state.
pub struct NativeWindow {
    window: Arc<winit::window::Window>,
    state: WindowState,
}

impl NativeWindow {
    /// Wraps a winit window.
    pub(crate) fn new(window: Arc<winit::window::Window>) -> Self {
        let size = window.inner_size();
        let state = WindowState {
            size: (size.width, size.height),
            scale_factor: window.scale_factor(),
            focused: window.has_focus(),
            minimized: window.is_minimized().unwrap_or(false),
        };
        Self { window, state }
    }

    /// Folds a window event into the tracked state.
    pub(crate) fn update_state(&mut self, event: &WindowEvent) {
        match event {
            WindowEvent::Resized { width, height } => self.state.size = (*width, *height),
            WindowEvent::ScaleFactorChanged { scale_factor } => {
                self.state.scale_factor = *scale_factor;
            }
            WindowEvent::Focused { focused } => self.state.focused = *focused,
            WindowEvent::Minimized => self.state.minimized = true,
            WindowEvent::Restored => self.state.minimized = false,
            WindowEvent::Occluded
            | WindowEvent::CloseRequested
            | WindowEvent::RedrawRequested
            | WindowEvent::CursorMoved { .. } => {}
        }
    }
}

impl PlatformWindow for NativeWindow {
    fn state(&self) -> WindowState {
        self.state
    }

    fn handle(&self) -> Option<NativeWindowHandle> {
        Some(NativeWindowHandle::new(self.window.clone()))
    }

    fn request_redraw(&self) {
        self.window.request_redraw();
    }

    fn set_minimized(&self, minimized: bool) {
        self.window.set_minimized(minimized);
    }

    fn set_size(&self, width: u32, height: u32) {
        let size = winit::dpi::LogicalSize::new(f64::from(width), f64::from(height));
        if self.window.request_inner_size(size).is_none() {
            tracing::warn!("the window could not be resized");
        }
    }

    fn is_minimized(&self) -> bool {
        self.window.is_minimized().unwrap_or(false)
    }

    fn set_fullscreen(&self, mode: crate::config::FullscreenMode) {
        match mode {
            crate::config::FullscreenMode::Windowed => self.window.set_fullscreen(None),
            crate::config::FullscreenMode::Borderless => {
                self.window
                    .set_fullscreen(Some(Fullscreen::Borderless(None)));
            }
            crate::config::FullscreenMode::Exclusive => {
                // Exclusive fullscreen needs a video mode; without one the
                // borderless mode is the closest thing that works.
                match self
                    .window
                    .current_monitor()
                    .and_then(|monitor| monitor.video_modes().next())
                {
                    Some(video) => {
                        self.window
                            .set_fullscreen(Some(Fullscreen::Exclusive(video)));
                    }
                    None => {
                        self.window
                            .set_fullscreen(Some(Fullscreen::Borderless(None)));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logical_size_divides_by_the_scale_factor() {
        let state = WindowState {
            size: (2560, 1440),
            scale_factor: 2.0,
            ..WindowState::default()
        };
        assert_eq!(state.logical_size(), (1280.0, 720.0));
    }

    #[test]
    fn a_fresh_window_has_no_area() {
        let state = WindowState::default();
        assert_eq!(state.width(), 0);
        assert_eq!(state.height(), 0);
        assert!(!state.focused);
    }
}
