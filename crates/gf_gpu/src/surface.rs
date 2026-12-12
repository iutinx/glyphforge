//! The surface: the swap chain a window presents through, and its lifecycle.
//!
//! Creating a surface is where the platform layer and the GPU layer meet:
//! the platform hands over a window handle and the GPU turns it into
//! something that can be drawn into and presented. Neither layer depends on
//! the other — the handle crosses as a `raw-window-handle` trait object
//! (docs/architecture.md 4.3).
//!
//! A surface has to survive three things happening to the window:
//!
//! - **Resizing.** The swap chain is reconfigured at the new size.
//! - **Minimising.** A minimised window has no drawable at all, so nothing is
//!   drawn and the surface is left unconfigured. Configuring a zero-sized
//!   surface panics inside `wgpu`, so the size is checked first.
//! - **Losing the surface.** `Lost` and `Outdated` are answered by
//!   reconfiguring and carrying on: a driver hiccup must not take the window
//!   down (docs/architecture.md 8.9).
//!
//! The frame is held by the surface while it is being drawn into, so a
//! reconfigure can never happen while a frame is alive — `wgpu` panics in
//! that case.

use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use wgpu::{
    Color, CompositeAlphaMode, CurrentSurfaceTexture, Device, PresentMode, Queue,
    RenderPassTimestampWrites, Surface, SurfaceConfiguration, SurfaceTexture, Texture,
    TextureFormat, TextureUsages, TextureView,
};

use crate::context::GpuContext;
use crate::error::{GpuError, Result};

/// How the engine wants the surface to present.
///
/// Vsync is the default because it is the only mode every platform supports
/// (docs/architecture.md 8.9).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PresentPolicy {
    /// Vsync through a first-in-first-out queue.
    #[default]
    Fifo,
    /// Mailbox: the newest frame replaces the queued one, without tearing.
    /// Not available on every platform.
    Mailbox,
    /// Immediate: no waiting at all, which tears.
    Immediate,
}

impl PresentPolicy {
    /// The mode this policy asks for.
    #[must_use]
    pub const fn mode(self) -> PresentMode {
        match self {
            Self::Fifo => PresentMode::Fifo,
            Self::Mailbox => PresentMode::Mailbox,
            Self::Immediate => PresentMode::Immediate,
        }
    }
}

/// What came of asking the surface for a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AcquireOutcome {
    /// A frame is held and can be drawn into.
    Ready,
    /// A frame is held, but the surface no longer matches the window: it is
    /// reconfigured before the next frame.
    Suboptimal,
    /// No frame was acquired. The reason says what to do about it.
    Skipped(SkipReason),
}

/// Why a frame could not be acquired.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipReason {
    /// The window is minimised: there is no drawable to draw into.
    Minimised,
    /// Another window covers this one.
    Occluded,
    /// The swap chain was busy. The frame is skipped and tried again.
    Timeout,
    /// The surface configuration was out of date and has been refreshed.
    Outdated,
    /// The driver rejected the request. The device's error handler has the
    /// details.
    Validation,
}

/// A frame the surface is holding, ready to be drawn into.
struct Frame {
    // The view is declared first so that it is dropped before the texture it
    // looks at.
    view: TextureView,
    texture: SurfaceTexture,
}

/// The surface: the swap chain a window presents through.
///
/// The surface owns the device and queue it needs, so the caller never has to
/// pass them around. The device and queue are cheap handles (a reference
/// count), so holding copies of them costs nothing.
pub struct GpuSurface<'window> {
    surface: Surface<'window>,
    device: Device,
    queue: Queue,
    config: SurfaceConfiguration,
    size: (u32, u32),
    /// Whether the window has a drawable at all.
    active: bool,
    /// Whether the surface has to be reconfigured before the next frame.
    stale: bool,
    frame: Option<Frame>,
}

impl<'window> GpuSurface<'window> {
    /// Creates a surface for a window.
    ///
    /// The handle comes from the platform layer and implements the
    /// `raw-window-handle` traits, which is all a GPU library needs to make
    /// a surface.
    ///
    /// The format is chosen to match the engine's colour convention (the
    /// surface is sRGB, docs/architecture.md 8.9) and the present mode
    /// follows the policy, falling back to vsync when the platform does not
    /// support what was asked for.
    ///
    /// # Errors
    ///
    /// Returns an error when the surface cannot be created, or when the
    /// adapter cannot present to it.
    pub fn create(
        context: &GpuContext,
        target: impl HasWindowHandle + HasDisplayHandle + Send + Sync + 'window,
        policy: PresentPolicy,
    ) -> Result<Self> {
        let surface = context.instance().create_surface(target)?;
        let capabilities = surface.get_capabilities(context.adapter());

        let format = choose_format(&capabilities.formats).ok_or(GpuError::UnsupportedSurface)?;
        let present_mode = choose_present_mode(policy.mode(), &capabilities.present_modes)
            .ok_or(GpuError::UnsupportedSurface)?;
        let alpha_mode = choose_alpha_mode(&capabilities.alpha_modes);

        // The default configuration is the adapter's own preference, which is
        // the right starting point for everything but the two fields the
        // engine has an opinion about.
        let mut config = surface
            .get_default_config(context.adapter(), 1, 1)
            .ok_or(GpuError::UnsupportedSurface)?;
        config.format = format;
        config.present_mode = present_mode;
        config.alpha_mode = alpha_mode;
        // The frame can be read back, so that a screenshot of the window
        // can be made (docs/architecture.md 8.10).
        config.usage = TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC;

        tracing::info!(
            format = ?format,
            present_mode = ?present_mode,
            alpha_mode = ?alpha_mode,
            "surface created"
        );

        Ok(Self {
            surface,
            device: context.device().clone(),
            queue: context.queue().clone(),
            config,
            size: (0, 0),
            active: false,
            stale: false,
            frame: None,
        })
    }

    /// The format the surface renders into.
    #[must_use]
    pub const fn format(&self) -> TextureFormat {
        self.config.format
    }

    /// The present mode in force.
    #[must_use]
    pub const fn present_mode(&self) -> PresentMode {
        self.config.present_mode
    }

    /// The size the swap chain is configured at.
    #[must_use]
    pub const fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Whether the window has a drawable.
    ///
    /// A minimised window has none, and nothing is drawn until it comes back.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// Tells the surface how big the window is.
    ///
    /// A size of zero means the window is minimised: the surface is left
    /// alone and nothing is drawn until a real size arrives. Any other size
    /// reconfigures the swap chain when it has changed.
    ///
    /// Returns whether the surface has a drawable.
    pub fn resize(&mut self, width: u32, height: u32) -> bool {
        if !has_drawable(width, height) {
            // A minimised window has no drawable, and configuring a
            // zero-sized surface panics inside wgpu. The size is remembered
            // so that the next real size is recognised as a change.
            self.active = false;
            self.size = (width, height);
            self.discard();
            return false;
        }

        self.active = true;
        if self.size != (width, height) {
            self.size = (width, height);
            self.config.width = width;
            self.config.height = height;
            self.reconfigure();
        }
        true
    }

    /// Asks for the next frame.
    ///
    /// The frame is held by the surface until it is presented or discarded,
    /// so it can be drawn into through [`GpuSurface::view`].
    ///
    /// # Errors
    ///
    /// Returns an error when the surface was lost and has to be recreated.
    pub fn acquire(&mut self) -> Result<AcquireOutcome> {
        if !self.active {
            return Ok(AcquireOutcome::Skipped(SkipReason::Minimised));
        }

        if self.stale {
            self.reconfigure();
            self.stale = false;
        }

        match self.surface.get_current_texture() {
            CurrentSurfaceTexture::Success(texture) => {
                self.hold(texture);
                Ok(AcquireOutcome::Ready)
            }
            CurrentSurfaceTexture::Suboptimal(texture) => {
                self.hold(texture);
                // The surface no longer matches the window. It is
                // reconfigured before the next frame, when the frame held
                // here has been presented and dropped.
                self.stale = true;
                Ok(AcquireOutcome::Suboptimal)
            }
            CurrentSurfaceTexture::Timeout => Ok(AcquireOutcome::Skipped(SkipReason::Timeout)),
            CurrentSurfaceTexture::Occluded => Ok(AcquireOutcome::Skipped(SkipReason::Occluded)),
            CurrentSurfaceTexture::Outdated => {
                // The configuration is out of date: refresh it and try again
                // on the next frame.
                self.stale = true;
                Ok(AcquireOutcome::Skipped(SkipReason::Outdated))
            }
            CurrentSurfaceTexture::Lost => Err(GpuError::SurfaceLost),
            CurrentSurfaceTexture::Validation => {
                Ok(AcquireOutcome::Skipped(SkipReason::Validation))
            }
        }
    }

    /// The view to draw the frame into.
    ///
    /// `None` when no frame is held.
    #[must_use]
    pub fn view(&self) -> Option<&TextureView> {
        self.frame.as_ref().map(|frame| &frame.view)
    }

    /// The texture of the held frame, for reading it back.
    ///
    /// `None` when no frame is held. The pixels of the frame can be
    /// copied out of it, which is how a screenshot of the window is
    /// made (docs/architecture.md 8.10).
    #[must_use]
    pub fn frame_texture(&self) -> Option<&Texture> {
        self.frame.as_ref().map(|frame| &frame.texture.texture)
    }

    /// Fills the held frame with a colour and submits the work.
    ///
    /// The colour is linear RGBA, which is what a render pass writes: the
    /// surface format is sRGB, so the driver encodes it on the way out.
    ///
    /// The timestamps are the ones the frame profiler measures the pass
    /// with, when there are any.
    ///
    /// Returns whether there was a frame to draw into.
    pub fn clear(
        &mut self,
        rgba: [f32; 4],
        timestamps: Option<RenderPassTimestampWrites<'_>>,
    ) -> bool {
        let Some(frame) = self.frame.as_ref() else {
            return false;
        };

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("clear"),
            });
        {
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &frame.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(Color {
                            r: f64::from(rgba[0]),
                            g: f64::from(rgba[1]),
                            b: f64::from(rgba[2]),
                            a: f64::from(rgba[3]),
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: timestamps,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        }
        self.queue.submit([encoder.finish()]);
        true
    }

    /// Presents the held frame.
    ///
    /// Does nothing when no frame is held.
    pub fn present(&mut self) {
        if let Some(frame) = self.frame.take() {
            let Frame { view, texture } = frame;
            // The view has to go before the texture it looks at.
            drop(view);
            self.queue.present(texture);
        }
    }

    /// Drops the held frame without presenting it.
    pub fn discard(&mut self) {
        self.frame = None;
    }

    /// The queue the surface submits through.
    #[must_use]
    pub const fn queue(&self) -> &Queue {
        &self.queue
    }

    /// Reconfigures the swap chain at the current size.
    fn reconfigure(&mut self) {
        // A frame that is still alive would make wgpu panic, so it goes
        // first.
        self.discard();
        self.surface.configure(&self.device, &self.config);
    }

    /// Keeps a frame for drawing.
    fn hold(&mut self, texture: SurfaceTexture) {
        let view = texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        self.frame = Some(Frame { view, texture });
    }
}

/// Whether a window size leaves a drawable to draw into.
///
/// A minimised window has none, and configuring a zero-sized surface panics
/// inside `wgpu`, so the size is checked before the surface is touched.
fn has_drawable(width: u32, height: u32) -> bool {
    width > 0 && height > 0
}

/// Chooses the format the surface renders into.
///
/// The engine writes sRGB-encoded colours (docs/architecture.md 8.9), so an
/// sRGB format is preferred; the adapter's own first choice is the
/// fallback.
fn choose_format(supported: &[TextureFormat]) -> Option<TextureFormat> {
    supported
        .iter()
        .copied()
        .find(|format| {
            matches!(
                format,
                TextureFormat::Bgra8UnormSrgb | TextureFormat::Rgba8UnormSrgb
            )
        })
        .or_else(|| supported.first().copied())
}

/// Chooses the present mode.
///
/// The requested mode is used when the platform supports it, otherwise vsync
/// is used: it is the only mode every platform supports.
fn choose_present_mode(requested: PresentMode, supported: &[PresentMode]) -> Option<PresentMode> {
    if supported.contains(&requested) {
        return Some(requested);
    }
    if supported.contains(&PresentMode::Fifo) {
        return Some(PresentMode::Fifo);
    }
    supported.first().copied()
}

/// Chooses how the alpha channel is composited.
///
/// The engine draws opaque frames, so the alpha channel is ignored where the
/// platform allows it.
fn choose_alpha_mode(supported: &[CompositeAlphaMode]) -> CompositeAlphaMode {
    if supported.contains(&CompositeAlphaMode::Opaque) {
        CompositeAlphaMode::Opaque
    } else {
        CompositeAlphaMode::Auto
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_minimised_window_has_no_drawable() {
        assert!(has_drawable(1280, 720));
        assert!(!has_drawable(0, 720));
        assert!(!has_drawable(1280, 0));
        assert!(!has_drawable(0, 0));
    }

    #[test]
    fn an_srgb_format_is_preferred() {
        let formats = [
            TextureFormat::Bgra8Unorm,
            TextureFormat::Bgra8UnormSrgb,
            TextureFormat::Rgba8UnormSrgb,
        ];
        assert_eq!(
            choose_format(&formats),
            Some(TextureFormat::Bgra8UnormSrgb),
            "the first sRGB format wins"
        );
    }

    #[test]
    fn the_adapters_choice_is_the_fallback() {
        let formats = [TextureFormat::Bgra8Unorm, TextureFormat::Rgba8Unorm];
        assert_eq!(choose_format(&formats), Some(TextureFormat::Bgra8Unorm));
    }

    #[test]
    fn no_formats_means_no_surface() {
        assert_eq!(choose_format(&[]), None);
    }

    #[test]
    fn a_supported_present_mode_is_kept() {
        let modes = [PresentMode::Fifo, PresentMode::Immediate];
        assert_eq!(
            choose_present_mode(PresentMode::Immediate, &modes),
            Some(PresentMode::Immediate)
        );
    }

    #[test]
    fn an_unsupported_present_mode_falls_back_to_vsync() {
        // Mailbox is a Windows thing; macOS has vsync and tearing only.
        let modes = [PresentMode::Fifo, PresentMode::Immediate];
        assert_eq!(
            choose_present_mode(PresentMode::Mailbox, &modes),
            Some(PresentMode::Fifo)
        );
    }

    #[test]
    fn vsync_is_the_last_resort() {
        let modes = [PresentMode::Immediate];
        assert_eq!(
            choose_present_mode(PresentMode::Mailbox, &modes),
            Some(PresentMode::Immediate)
        );
        assert_eq!(choose_present_mode(PresentMode::Fifo, &[]), None);
    }

    #[test]
    fn opaque_compositing_is_preferred() {
        assert_eq!(
            choose_alpha_mode(&[
                CompositeAlphaMode::Opaque,
                CompositeAlphaMode::PreMultiplied
            ]),
            CompositeAlphaMode::Opaque
        );
    }

    #[test]
    fn compositing_falls_back_to_the_driver() {
        assert_eq!(
            choose_alpha_mode(&[CompositeAlphaMode::Auto]),
            CompositeAlphaMode::Auto
        );
    }

    #[test]
    fn the_policy_maps_onto_wgpu_modes() {
        assert_eq!(PresentPolicy::Fifo.mode(), PresentMode::Fifo);
        assert_eq!(PresentPolicy::Mailbox.mode(), PresentMode::Mailbox);
        assert_eq!(PresentPolicy::Immediate.mode(), PresentMode::Immediate);
        assert_eq!(PresentPolicy::default(), PresentPolicy::Fifo);
    }
}
