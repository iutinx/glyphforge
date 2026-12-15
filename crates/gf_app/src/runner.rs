//! The main loop.
//!
//! The loop runs on the main thread, because macOS wants the event loop
//! and the window there (docs/architecture.md 5.4). The simulation runs
//! at its own rate inside it, and the rest of the frame runs once a
//! frame.

use gf_platform::config::PlatformConfig;
use gf_platform::events::WindowEvent;
use gf_platform::platform::{Flow, Platform, PlatformContext};
use gf_platform::window::PlatformWindow;

use crate::app::{App, AppError, clone_error};
use crate::stages::FrameStage;

impl App {
    /// Runs the app in a window, until the window is closed.
    ///
    /// # Errors
    ///
    /// Returns an error when the platform cannot be started, when a
    /// plugin is missing something, or when a stage of the frame fails.
    pub fn run(&mut self, config: PlatformConfig) -> Result<(), AppError> {
        if let Some(error) = self.error() {
            return Err(clone_error(error));
        }

        let platform =
            Platform::new(config).map_err(|error| AppError::Platform(error.to_string()))?;

        let mut failure: Option<AppError> = None;
        platform
            .run(|event, context| {
                self.on_window_event(event);
                if let Err(error) = self.frame(context) {
                    failure = Some(error);
                    return Flow::Exit;
                }
                Flow::Wait
            })
            .map_err(|error| AppError::Platform(error.to_string()))?;

        match failure {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// Draws one frame.
    ///
    /// The stages run in their order, and a stage that failed stops the
    /// frame: the app says so (docs/architecture.md 5.2).
    fn frame(&mut self, context: &mut PlatformContext<'_>) -> Result<(), AppError> {
        self.set_window(context);

        // A fullscreen request a plugin left is applied where the window
        // lives, before anything draws (docs/architecture.md 12.4).
        if let Some(mode) = self.take_fullscreen_request()
            && let Some(window) = context.window()
        {
            window.set_fullscreen(mode);
        }

        // The stages of the frame. The raw input of the frame becomes
        // the actions of the frame before the Input stage runs, and the
        // SimDriver stage runs the ticks of the simulation.
        for stage in FrameStage::ALL {
            if stage == FrameStage::Input {
                for event in context.take_input_events() {
                    // The last event of the frame is kept for the screens
                    // that need the raw event and not the action: the
                    // rebinding of docs/architecture.md 12.1 is the next
                    // key or button of the player.
                    self.remember_raw_event(event.clone());
                    self.input_mut().handle_event(&event);
                }
            }
            self.run_stage(stage);
            if let Some(error) = self.error() {
                return Err(clone_error(error));
            }
        }

        // The edges of the frame are gone: a key that went down is an
        // edge of the frame it happened in.
        self.input_mut().end_frame();

        // Ask for the next frame. A minimised window is left alone:
        // there is nothing to draw, and asking would spin the CPU for
        // no reason.
        if !self.window_state().minimized {
            context.request_redraw();
        }
        Ok(())
    }

    /// Remembers what the window told the app.
    fn on_window_event(&mut self, event: WindowEvent) {
        let _ = self;
        match event {
            WindowEvent::Resized { width, height } => {
                tracing::info!(width, height, "window resized");
            }
            WindowEvent::ScaleFactorChanged { scale_factor } => {
                tracing::info!(scale_factor, "display scale factor changed");
            }
            WindowEvent::Focused { focused } => {
                tracing::info!(focused, "focus changed");
            }
            WindowEvent::Minimized => tracing::info!("window minimised"),
            WindowEvent::Restored => tracing::info!("window restored"),
            WindowEvent::Occluded => tracing::info!("window occluded"),
            WindowEvent::CloseRequested => {
                tracing::info!("close requested");
            }
            WindowEvent::RedrawRequested | WindowEvent::CursorMoved { .. } => {}
        }
    }

    /// Remembers the state of the window and its handle.
    fn set_window(&mut self, context: &mut PlatformContext<'_>) {
        self.set_window_state(*context.state());
        self.set_window_handle(context.window().and_then(PlatformWindow::handle));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_has_a_window_before_there_is_one() {
        let app = App::new();
        assert!(app.window_handle().is_none());
    }
}
