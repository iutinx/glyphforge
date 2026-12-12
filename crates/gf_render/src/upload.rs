//! The uploads: the atlas of glyphs, and the cells of a layer.

use gf_core::glam::UVec2;
use wgpu::{
    Device, Extent3d, Origin3d, Queue, TexelCopyBufferLayout, TexelCopyTextureInfo, Texture,
    TextureAspect, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages, TextureView,
    TextureViewDescriptor,
};

/// The atlas of glyphs, on the GPU.
///
/// The atlas is a grid of cells, one byte of coverage per pixel, which is
/// what the shader samples (docs/architecture.md appendix B).
pub struct AtlasTexture {
    texture: Texture,
    view: TextureView,
    size: UVec2,
}

impl AtlasTexture {
    /// Uploads an atlas.
    ///
    /// The coverage is the image of the atlas, one byte per pixel, row by
    /// row.
    #[must_use]
    pub fn new(device: &Device, size: UVec2, coverage: &[u8]) -> Self {
        let texture = device.create_texture(&TextureDescriptor {
            label: Some("atlas"),
            size: Extent3d {
                width: size.x,
                height: size.y,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            // One byte of coverage per pixel: the format the shader
            // samples with `textureLoad`.
            format: TextureFormat::R8Unorm,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
        });

        let extent = Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        };
        device.queue().write_texture(
            TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: Origin3d::ZERO,
                aspect: TextureAspect::All,
            },
            coverage,
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size.x),
                rows_per_image: Some(size.y),
            },
            extent,
        );

        let view = texture.create_view(&TextureViewDescriptor::default());

        Self {
            texture,
            view,
            size,
        }
    }

    /// The view of the atlas, for the bind group.
    #[must_use]
    pub const fn view(&self) -> &TextureView {
        &self.view
    }

    /// The size of the atlas, in pixels.
    #[must_use]
    pub const fn size(&self) -> UVec2 {
        self.size
    }

    /// The texture of the atlas, for the copies that read it back.
    #[must_use]
    pub const fn texture(&self) -> &Texture {
        &self.texture
    }
}

/// Uploads the cells of a layer into a buffer.
///
/// The cells are the bytes of the cell grid, so they go to the GPU as
/// they are (docs/architecture.md 8.4).
pub fn upload_cells(queue: &Queue, buffer: &wgpu::Buffer, cells: &[u8]) {
    if cells.is_empty() {
        return;
    }
    queue.write_buffer(buffer, 0, cells);
}
