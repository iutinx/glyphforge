//! The live window of the spike: the instrument of the tuning.
//!
//! The picture of a spike is judged by eye, and the eye needs to move:
//! to pan the world, to turn the knobs, to see what another mode looks
//! like. So the spike has a window, and its keys are the knobs.
//!
//! The keys
//!
//! | The key | What it does |
//! |---|---|
//! | the arrows | pan the world |
//! | `1`, `2`, `3` | the ramp, the edges, the shape matching, for every material |
//! | `0` | the modes of the materials, as they are written |
//! | `e` | the edges over the glyph of the cell |
//! | `[`, `]` | the curve of the brightness |
//! | `-`, `=` | how strong an edge has to be |
//! | `;`, `'` | how much the shape of the glyph counts |
//! | `,`, `.` | how much the edge of the glyph counts |
//! | `p` | write the window out as a picture |
//! | `escape` | quit |

use gf_gpu::{AcquireOutcome, GpuSurface, PresentPolicy};
use gf_platform::config::PlatformConfig;
use gf_platform::events::{Key, NamedKey, RawInputEvent, WindowEvent};
use gf_platform::platform::{Flow, Platform};
use gf_platform::window::{PlatformWindow, WindowState};

use crate::Options;
use crate::material::Mode;
use crate::snap::Snap;
use crate::world::World;

/// Runs the window until it is closed.
///
/// # Errors
///
/// Returns an error when the window cannot be made, or when a frame
/// cannot be drawn.
pub fn run(options: &Options) -> anyhow::Result<()> {
    let mut world = World::new(options)?;

    let config = PlatformConfig {
        title: "Glyphforge, spike S1".to_string(),
        width: options.size.x,
        height: options.size.y,
        app_name: "glyphforge-spike-s1".to_string(),
        exit_after: options.seconds.map(std::time::Duration::from_secs),
        ..PlatformConfig::default()
    };

    let platform = Platform::new(config)?;
    let mut surface: Option<GpuSurface<'static>> = None;
    let mut keys = Keys::default();
    let mut frame: u64 = 0;
    let mut save = false;

    tracing::info!(
        "the window is open: the arrows pan, 1 2 3 are the modes, p writes a picture, escape quits"
    );

    platform
        .run(|event, context| {
            match event {
                WindowEvent::CloseRequested => return Flow::Exit,
                WindowEvent::Resized { width, height } => {
                    tracing::info!(width, height, "the window is resized");
                }
                _ => {}
            }

            for input in context.take_input_events() {
                if let RawInputEvent::Key {
                    key,
                    pressed,
                    repeat: _,
                    text: _,
                } = input
                {
                    if pressed && key == Key::Named(NamedKey::Escape) {
                        return Flow::Exit;
                    }
                    keys.press(key, pressed);
                    if pressed && key == Key::Character('p') {
                        save = true;
                    }
                    turn(&mut world, key, pressed);
                }
            }

            // The camera pans while the arrows are held, and the water moves.
            world.camera[0] += f32::from(keys.x) * 12.0;
            world.camera[1] += f32::from(keys.y) * 12.0;
            world.time += 1.0 / 60.0;

            // The surface is made once the window exists.
            let handle = context.window().and_then(PlatformWindow::handle);
            if surface.is_none()
                && let Some(handle) = handle.clone()
            {
                match GpuSurface::create(&world.context, handle, PresentPolicy::default()) {
                    Ok(created) => surface = Some(created),
                    Err(error) => {
                        tracing::error!(%error, "the surface could not be made");
                        return Flow::Exit;
                    }
                }
            }

            let state = *context.state();
            if let Some(surface) = surface.as_mut() {
                match draw(&mut world, surface, state) {
                    Ok(()) => {}
                    Err(error) => tracing::error!(%error, "the frame could not be drawn"),
                }
            }

            frame = frame.saturating_add(1);
            if frame.is_multiple_of(60) {
                tracing::info!(frame, "the window is drawing");
            }
            if save {
                save = false;
                if let Some(surface) = surface.as_mut() {
                    save_window(&world.context, surface, &options.png);
                }
            }

            if !state.minimized {
                context.request_redraw();
            }

            Flow::Wait
        })
        .map_err(|error| anyhow::anyhow!(error))
}

/// Writes the window out as a picture.
///
/// The swap chain is in blue, green, red and alpha, and a picture is
/// in red, green, blue and alpha.
fn save_window(context: &gf_gpu::GpuContext, surface: &GpuSurface<'_>, path: &std::path::Path) {
    let Some(texture) = surface.frame_texture() else {
        return;
    };
    let size = gf_core::glam::UVec2::new(surface.size().0, surface.size().1);
    let pixels = match gf_render::offscreen::read_texture(context, texture, size) {
        Ok(pixels) => pixels,
        Err(error) => {
            tracing::error!(%error, "the window could not be read");
            return;
        }
    };
    let mut rgba = pixels;
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    if let Err(error) = crate::write_png(path, size, &rgba) {
        tracing::error!(%error, "the picture could not be written");
    }
}

/// Draws one frame of the world into the window.
fn draw(world: &mut World, surface: &mut GpuSurface<'_>, state: WindowState) -> anyhow::Result<()> {
    if state.minimized {
        // A minimised window has no drawable.
        surface.resize(0, 0);
        return Ok(());
    }
    surface.resize(state.width(), state.height());
    match surface.acquire() {
        Ok(AcquireOutcome::Ready | AcquireOutcome::Suboptimal) => {}
        Ok(AcquireOutcome::Skipped(reason)) => {
            tracing::debug!(?reason, "the frame is skipped");
            return Ok(());
        }
        Err(error) => return Err(error.into()),
    }

    let Some(view) = surface.view() else {
        return Ok(());
    };
    let format = surface.format();

    let mut encoder =
        world
            .context
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame"),
            });
    world.render(&mut encoder, None);
    world.context.queue().submit([encoder.finish()]);
    world.draw_layers(view, format, None)?;

    surface.present();
    Ok(())
}

/// Turns a knob, or a mode, when a key goes down.
fn turn(world: &mut World, key: Key, pressed: bool) {
    if !pressed {
        return;
    }
    let mut changed = true;
    match key {
        Key::Character('1') => world.mode = Some(Mode::Ramp),
        Key::Character('2') => world.mode = Some(Mode::Edge),
        Key::Character('3') => world.mode = Some(Mode::Shape),
        Key::Character('0') => world.mode = None,
        Key::Character('e' | 'E') => world.edges = !world.edges,
        Key::Character('s' | 'S') => {
            // The snap of the camera: free, a cell, or a quarter of a
            // cell.
            world.snap = match world.snap {
                Snap::None => Snap::Cell,
                Snap::Cell => Snap::Quarter,
                Snap::Quarter => Snap::None,
            };
        }
        Key::Character('h' | 'H') => {
            world.knobs.hysteresis = if world.knobs.hysteresis > 0.0 {
                0.0
            } else {
                0.15
            };
        }
        Key::Character('[') => world.knobs.gamma = (world.knobs.gamma - 0.05).max(0.05),
        Key::Character(']') => world.knobs.gamma = (world.knobs.gamma + 0.05).min(4.0),
        Key::Character('-') => {
            world.knobs.edge_threshold = (world.knobs.edge_threshold - 0.01).max(0.0);
        }
        Key::Character('=') => {
            world.knobs.edge_threshold = (world.knobs.edge_threshold + 0.01).min(1.0);
        }
        Key::Character(';') => {
            let mut weights = world.knobs.weights_or();
            weights[1] = (weights[1] - 0.1).max(0.0);
            world.knobs.match_weights = Some(weights);
        }
        Key::Character('\'') => {
            let mut weights = world.knobs.weights_or();
            weights[1] = (weights[1] + 0.1).min(4.0);
            world.knobs.match_weights = Some(weights);
        }
        Key::Character(',') => {
            let mut weights = world.knobs.weights_or();
            weights[2] = (weights[2] - 0.1).max(0.0);
            world.knobs.match_weights = Some(weights);
        }
        Key::Character('.') => {
            let mut weights = world.knobs.weights_or();
            weights[2] = (weights[2] + 0.1).min(4.0);
            world.knobs.match_weights = Some(weights);
        }
        _ => changed = false,
    }

    if changed {
        world.apply();
        tracing::info!(
            mode = ?world.mode,
            edges = world.edges,
            snap = world.snap.name(),
            knobs = world.knobs.describe(),
            "the settings of the moment"
        );
    }
}

/// The keys that are held down.
#[derive(Clone, Copy, Debug, Default)]
struct Keys {
    /// The way the camera goes, in x.
    x: i8,
    /// The way the camera goes, in y.
    y: i8,
}

impl Keys {
    /// Notes that a key went down, or came up.
    fn press(&mut self, key: Key, pressed: bool) {
        let (x, y) = match key {
            Key::Named(NamedKey::ArrowLeft) => (-1_i8, 0_i8),
            Key::Named(NamedKey::ArrowRight) => (1_i8, 0_i8),
            Key::Named(NamedKey::ArrowUp) => (0_i8, -1_i8),
            Key::Named(NamedKey::ArrowDown) => (0_i8, 1_i8),
            _ => return,
        };
        if pressed {
            self.x = x;
            self.y = y;
        } else if self.x == x && self.y == y {
            self.x = 0;
            self.y = 0;
        }
    }
}
