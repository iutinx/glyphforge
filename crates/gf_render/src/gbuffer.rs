//! The G-buffer: what the scene pass writes, one target per pixel of the
//! picture.
//!
//! The scene pass draws the world into four targets in one go
//! (docs/architecture.md 8.1, 8.3): the colour of the surfaces, the way
//! they face, how far away they are, and which material they are. The
//! lighting pass and the glyphize read them; until then, the debug view
//! of the renderer shows each one on its own.
//!
//! The targets are the size of the picture, which is the size of the
//! window: the supersample of the G-buffer is one, which is what spike
//! S1 settled (docs/adr/spike-s1.md). A cell of the picture covers the
//! block of pixels of its own size, and glyphize reads that block.
//!
//! The clear of each target is a value of its own, and the values are
//! the ones the world that is *not* drawn reads as:
//!
//! - the albedo is transparent: nothing is there;
//! - the normal is the encoded face-up one: the ground that is not
//!   drawn is flat;
//! - the depth is zero: what is not drawn is as near as the camera
//!   itself;
//! - the material is zero: no material.
//!
//! The normal is `Rgba8Unorm` with three numbers, which is what spike S1
//! chose: the banding of an eight-bit normal is under the resolution of
//! an eight-bit picture, and the bandwidth is the same. The encoding of
//! the normal is the plain one: `(n + 1) / 2`, so a normal that faces up
//! is stored as half red, half green, a whole blue. The depth is a
//! colour attachment and not a hardware depth buffer: the order of the
//! drawing is the painter's one, and the order comes from the extract
//! (docs/architecture.md 8.3).

use gf_core::glam::UVec2;
use wgpu::{Device, Texture, TextureFormat, TextureUsages, TextureView};

/// The format of the albedo: sRGB bytes, the way an artist thinks of a
/// colour. The shader writes linear light, and the driver encodes it on
/// the way out.
pub const ALBEDO_FORMAT: TextureFormat = TextureFormat::Rgba8UnormSrgb;

/// The format of the normal: the three numbers of it, encoded, and a
/// fourth byte to spare.
pub const NORMAL_FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;

/// The format of the depth: a whole float, as a colour attachment. There
/// is no hardware depth buffer: the painter's order rules.
pub const DEPTH_FORMAT: TextureFormat = TextureFormat::R32Float;

/// The format of the material: the number of it, sixteen bits.
pub const MATERIAL_FORMAT: TextureFormat = TextureFormat::R16Uint;

/// The format of the emissive target: HDR glow source, linear light.
pub const EMISSIVE_FORMAT: TextureFormat = TextureFormat::Rgba16Float;
/// The format of the target of the shadows: how much of the light reaches
/// a pixel, of eight bits (a baked shadow of a painted layer).
pub const SHADOW_FORMAT: TextureFormat = TextureFormat::R8Unorm;

/// What a target of the G-buffer is used for. A target is drawn into,
/// copied out of for the readback, written to in tests, and sampled by
/// the debug view.
fn usages() -> TextureUsages {
    TextureUsages::RENDER_ATTACHMENT
        | TextureUsages::COPY_SRC
        | TextureUsages::COPY_DST
        | TextureUsages::TEXTURE_BINDING
}

/// One target of the G-buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GBufferTarget {
    /// The colour of the surfaces.
    Albedo,
    /// The way the surfaces face.
    Normal,
    /// How far away the surfaces are.
    Depth,
    /// Which material the surfaces are.
    Material,
    /// Emissive glow source.
    Emissive,
    /// How much of the light reaches a pixel: one is the light, and zero is
    /// the shadow of a painted layer.
    Shadow,
}

impl GBufferTarget {
    /// The format of the target.
    #[must_use]
    pub const fn format(self) -> TextureFormat {
        match self {
            Self::Albedo => ALBEDO_FORMAT,
            Self::Normal => NORMAL_FORMAT,
            Self::Depth => DEPTH_FORMAT,
            Self::Material => MATERIAL_FORMAT,
            Self::Emissive => EMISSIVE_FORMAT,
            Self::Shadow => SHADOW_FORMAT,
        }
    }
}

/// The G-buffer: the five targets of one picture.
pub struct GBuffer {
    size: UVec2,
    albedo: Target,
    normal: Target,
    depth: Target,
    material: Target,
    emissive: Target,
    shadow: Target,
}

/// One target: the texture and the view a pass draws into.
struct Target {
    texture: Texture,
    view: TextureView,
}

impl GBuffer {
    /// Creates the G-buffer of a picture.
    #[must_use]
    pub fn new(device: &Device, size: UVec2) -> Self {
        Self {
            size,
            albedo: target(device, size, "gbuffer albedo", ALBEDO_FORMAT),
            normal: target(device, size, "gbuffer normal", NORMAL_FORMAT),
            depth: target(device, size, "gbuffer depth", DEPTH_FORMAT),
            material: target(device, size, "gbuffer material", MATERIAL_FORMAT),
            emissive: target(device, size, "gbuffer emissive", EMISSIVE_FORMAT),
            shadow: target(device, size, "gbuffer shadow", SHADOW_FORMAT),
        }
    }

    /// Makes the G-buffer the size of a new picture.
    ///
    /// A target that is already the right size stays; the others are
    /// made again. The history of the world layer, when glyphize keeps
    /// one, resets with a resize (docs/architecture.md 8.7) — there is
    /// none yet, that is milestone 4.
    pub fn resize(&mut self, device: &Device, size: UVec2) {
        if size == self.size {
            return;
        }
        *self = Self::new(device, size);
    }

    /// The size of the picture, in pixels.
    #[must_use]
    pub const fn size(&self) -> UVec2 {
        self.size
    }

    /// The view a pass draws the target into.
    #[must_use]
    pub fn view(&self, target: GBufferTarget) -> &TextureView {
        match target {
            GBufferTarget::Albedo => &self.albedo.view,
            GBufferTarget::Normal => &self.normal.view,
            GBufferTarget::Depth => &self.depth.view,
            GBufferTarget::Material => &self.material.view,
            GBufferTarget::Emissive => &self.emissive.view,
            GBufferTarget::Shadow => &self.shadow.view,
        }
    }

    /// The texture of a target, for the readback and the debug view.
    #[must_use]
    pub fn texture(&self, target: GBufferTarget) -> &Texture {
        match target {
            GBufferTarget::Albedo => &self.albedo.texture,
            GBufferTarget::Normal => &self.normal.texture,
            GBufferTarget::Depth => &self.depth.texture,
            GBufferTarget::Material => &self.material.texture,
            GBufferTarget::Emissive => &self.emissive.texture,
            GBufferTarget::Shadow => &self.shadow.texture,
        }
    }
}

/// Makes one target.
fn target(device: &Device, size: UVec2, label: &'static str, format: TextureFormat) -> Target {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: usages(),
        view_formats: &[],
        texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    Target { texture, view }
}

/// The format of the hardware depth attachment the meshes test against.
///
/// The depth is a whole float, and the range is the plain one: zero is
/// the near plane and one is the far plane (docs/architecture.md 8.3).
pub const HARDWARE_DEPTH_FORMAT: TextureFormat = TextureFormat::Depth32Float;

/// The hardware depth attachment of the picture.
///
/// The G-buffer's depth is a **colour** target and nothing in the scene
/// pass tests against it: the painter's order rules there
/// (docs/architecture.md 8.3). A mesh sorts by the same value the tiles
/// write, so a hardware attachment is *seeded* from the G-buffer's depth
/// and the meshes draw against it (ADR 0009, D6). The seed is a separate
/// pass because it reads the G-buffer's depth while the mesh pass writes
/// it: the same texture cannot be both in one pass.
///
/// The attachment is of the size of the picture, and it is not the
/// G-buffer's depth: it is the value the meshes test against, which the
/// lighting and the glyphize do not read.
pub struct DepthBuffer {
    texture: Texture,
    view: TextureView,
    size: UVec2,
}

impl DepthBuffer {
    /// Makes the attachment of a picture.
    #[must_use]
    pub fn new(device: &Device, size: UVec2) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("depth of the meshes"),
            size: wgpu::Extent3d {
                width: size.x.max(1),
                height: size.y.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HARDWARE_DEPTH_FORMAT,
            usage: TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            texture,
            view,
            size,
        }
    }

    /// Makes the attachment the size of a new picture.
    pub fn resize(&mut self, device: &Device, size: UVec2) {
        if size == self.size {
            return;
        }
        *self = Self::new(device, size);
    }

    /// The size of the picture, in pixels.
    #[must_use]
    pub const fn size(&self) -> UVec2 {
        self.size
    }

    /// The view a pass draws into.
    #[must_use]
    pub const fn view(&self) -> &TextureView {
        &self.view
    }

    /// The texture of the attachment.
    #[must_use]
    pub const fn texture(&self) -> &Texture {
        &self.texture
    }
}
