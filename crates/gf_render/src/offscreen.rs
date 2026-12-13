//! Rendering away from the window, and reading the pixels back.
//!
//! This is how the engine makes its screenshots and its golden images
//! (docs/architecture.md 8.10, 15.2): a frame is rendered into a
//! texture of its own, and the pixels are read back.

use gf_core::glam::UVec2;
use gf_gpu::{FrameTimer, GpuContext};
use wgpu::{
    Buffer, BufferDescriptor, BufferUsages, CommandEncoderDescriptor, Device, Extent3d, MapMode,
    Origin3d, PollType, TexelCopyBufferInfo, TexelCopyBufferLayout, TexelCopyTextureInfo, Texture,
    TextureAspect, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages, TextureView,
    TextureViewDescriptor,
};

use crate::error::RenderError;
use crate::present::{Layer, PresentPass};

/// Reads the pixels of a texture back.
///
/// The pixels come back as they are stored: four bytes per pixel, row by
/// row, with the padding between the rows taken out.
///
/// # Errors
///
/// Returns an error when the pixels cannot be read back.
pub fn read_texture(
    context: &GpuContext,
    texture: &Texture,
    size: UVec2,
) -> Result<Vec<u8>, RenderError> {
    read_texture_block(context, texture, size, 4)
}

/// Reads the bytes of a texture back, so many to a pixel.
///
/// The rows come back one after the other, with the padding the driver
/// wants between them taken out, so the picture is a plain block of
/// bytes. The targets of the G-buffer are not all four bytes to a pixel:
/// the material is two, and the readback of it says so.
///
/// # Errors
///
/// Returns an error when the bytes cannot be read back.
pub fn read_texture_block(
    context: &GpuContext,
    texture: &Texture,
    size: UVec2,
    bytes_per_pixel: u64,
) -> Result<Vec<u8>, RenderError> {
    let device = context.device();
    let width = u64::from(size.x);
    let height = u64::from(size.y);
    let bytes_per_row = width * bytes_per_pixel;
    let padded = bytes_per_row.div_ceil(ROW_ALIGNMENT) * ROW_ALIGNMENT;

    let buffer = device.create_buffer(&BufferDescriptor {
        label: Some("readback"),
        size: padded * height,
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
        label: Some("readback"),
    });
    encoder.copy_texture_to_buffer(
        TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: Origin3d::ZERO,
            aspect: TextureAspect::All,
        },
        TexelCopyBufferInfo {
            buffer: &buffer,
            layout: TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(u32::try_from(padded).unwrap_or(u32::MAX)),
                rows_per_image: Some(u32::try_from(height).unwrap_or(u32::MAX)),
            },
        },
        Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
    );
    context.queue().submit([encoder.finish()]);

    let padded_bytes = read_back(device, &buffer)?;
    Ok(unpad(&padded_bytes, size, padded, bytes_per_pixel))
}

/// The alignment a row of pixels needs in a buffer, in bytes.
///
/// The driver wants the rows of a copy to start at a multiple of this.
const ROW_ALIGNMENT: u64 = 256;

/// A texture to render into, away from the window.
pub struct Offscreen {
    texture: Texture,
    view: TextureView,
    size: UVec2,
    format: TextureFormat,
}

impl Offscreen {
    /// Creates the texture.
    ///
    /// The format is the sRGB one the window uses, so that the pixels
    /// that come back are the pixels the window shows.
    #[must_use]
    pub fn new(device: &Device, size: UVec2) -> Self {
        Self::new_with_format(device, size, TextureFormat::Rgba8UnormSrgb)
    }

    /// Creates the texture with a format of its own.
    #[must_use]
    pub fn new_with_format(device: &Device, size: UVec2, format: TextureFormat) -> Self {
        Self::new_with_usage(
            device,
            size,
            format,
            TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        )
    }

    /// Creates an offscreen texture that can also be sampled by a UI or editor pass.
    #[must_use]
    pub fn new_sampled(device: &Device, size: UVec2, format: TextureFormat) -> Self {
        Self::new_with_usage(
            device,
            size,
            format,
            TextureUsages::RENDER_ATTACHMENT
                | TextureUsages::COPY_SRC
                | TextureUsages::TEXTURE_BINDING,
        )
    }

    /// Creates an offscreen texture with explicit [`TextureUsages`].
    #[must_use]
    pub fn new_with_usage(
        device: &Device,
        size: UVec2,
        format: TextureFormat,
        usage: TextureUsages,
    ) -> Self {
        let texture = device.create_texture(&TextureDescriptor {
            label: Some("offscreen"),
            size: Extent3d {
                width: size.x,
                height: size.y,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
            texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
        });
        let view = texture.create_view(&TextureViewDescriptor::default());

        Self {
            texture,
            view,
            size,
            format,
        }
    }

    /// The underlying GPU texture.
    #[must_use]
    pub const fn texture(&self) -> &Texture {
        &self.texture
    }

    /// The view of the texture, for the pass to draw into.
    #[must_use]
    pub const fn view(&self) -> &TextureView {
        &self.view
    }

    /// The size of the texture, in pixels.
    #[must_use]
    pub const fn size(&self) -> UVec2 {
        self.size
    }

    /// The format of the texture.
    #[must_use]
    pub const fn format(&self) -> TextureFormat {
        self.format
    }

    /// Draws a layer into the texture, and does not read the pixels back.
    ///
    /// This is for the frames that are only there to be measured: the
    /// reading of a frame is a few frames late, so a few frames have to be
    /// drawn before there is a reading at all.
    ///
    /// # Errors
    ///
    /// Returns an error when the pipeline cannot be built.
    pub fn draw(
        &self,
        context: &GpuContext,
        pass: &mut PresentPass,
        layer: &Layer,
        timer: Option<&FrameTimer>,
    ) -> Result<(), RenderError> {
        pass.draw_layer(context, &self.view, layer, self.format, timer)
    }

    /// Reads the pixels of the texture back.
    ///
    /// The pixels come back as they are stored: four bytes per pixel,
    /// red, green, blue and alpha, row by row. The padding the driver
    /// wants between the rows is taken out, so the picture is a plain
    /// block of bytes.
    ///
    /// # Errors
    ///
    /// Returns an error when the pixels cannot be read back.
    pub fn read(&self, context: &GpuContext) -> Result<Vec<u8>, RenderError> {
        read_texture(context, &self.texture, self.size)
    }

    /// Draws a layer into the texture and reads the pixels back.
    ///
    /// The pixels come back as they are stored: four bytes per pixel,
    /// red, green, blue and alpha, row by row. The padding the driver
    /// wants between the rows is taken out, so the picture is a plain
    /// image.
    ///
    /// # Errors
    ///
    /// Returns an error when the pipeline cannot be built or when the
    /// pixels cannot be read back.
    pub fn render(
        &self,
        context: &GpuContext,
        pass: &mut PresentPass,
        layer: &Layer,
        timer: Option<&FrameTimer>,
    ) -> Result<Vec<u8>, RenderError> {
        let device = context.device();

        let width = u64::from(self.size.x);
        let height = u64::from(self.size.y);
        let bytes_per_row = width * 4;
        let padded = bytes_per_row.div_ceil(ROW_ALIGNMENT) * ROW_ALIGNMENT;

        let buffer = device.create_buffer(&BufferDescriptor {
            label: Some("readback"),
            size: padded * height,
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
            label: Some("offscreen"),
        });
        pass.draw_layer(context, &self.view, layer, self.format, timer)?;
        encoder.copy_texture_to_buffer(
            TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: Origin3d::ZERO,
                aspect: TextureAspect::All,
            },
            TexelCopyBufferInfo {
                buffer: &buffer,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(u32::try_from(padded).unwrap_or(u32::MAX)),
                    rows_per_image: Some(u32::try_from(height).unwrap_or(u32::MAX)),
                },
            },
            Extent3d {
                width: self.size.x,
                height: self.size.y,
                depth_or_array_layers: 1,
            },
        );
        context.queue().submit([encoder.finish()]);

        let padded = read_back(device, &buffer)?;
        Ok(unpad(
            &padded,
            self.size,
            padded_bytes_per_row(self.size, 4),
            4,
        ))
    }
}

/// The width of a row of the readback, in bytes, with the padding.
fn padded_bytes_per_row(size: UVec2, bytes_per_pixel: u64) -> u64 {
    let bytes = u64::from(size.x) * bytes_per_pixel;
    bytes.div_ceil(ROW_ALIGNMENT) * ROW_ALIGNMENT
}

/// Takes the padding out of the rows of a picture.
fn unpad(padded: &[u8], size: UVec2, padded_bytes_per_row: u64, bytes_per_pixel: u64) -> Vec<u8> {
    let stride = usize::try_from(u64::from(size.x) * bytes_per_pixel).unwrap_or(0);
    let height = u64::from(size.y);
    let rows = usize::try_from(height).unwrap_or(0);
    let mut pixels = Vec::with_capacity(stride * rows);
    for y in 0..height {
        let start = usize::try_from(y * padded_bytes_per_row).unwrap_or(0);
        let row = padded.get(start..start + stride);
        if let Some(row) = row {
            pixels.extend_from_slice(row);
        }
    }
    pixels
}

/// Reads the pixels of a buffer back.
fn read_back(device: &Device, buffer: &Buffer) -> Result<Vec<u8>, RenderError> {
    let slice = buffer.slice(..);

    let (sender, receiver) = std::sync::mpsc::channel();
    slice.map_async(MapMode::Read, move |result| {
        let _ = sender.send(result);
    });

    // The pixels are only ready when the device has done the work, and
    // the callback above is called when it has.
    device
        .poll(PollType::wait_indefinitely())
        .map_err(|error| RenderError::Pipeline {
            message: format!("the pixels could not be read back: {error}"),
        })?;

    receiver
        .recv()
        .map_err(|error| RenderError::Pipeline {
            message: format!("the pixels could not be read back: {error}"),
        })?
        .map_err(|error| RenderError::Pipeline {
            message: format!("the pixels could not be read back: {error}"),
        })?;

    let data = slice
        .get_mapped_range()
        .map_err(|error| RenderError::Pipeline {
            message: format!("the pixels could not be read back: {error}"),
        })?;
    let pixels = data.to_vec();
    drop(data);
    buffer.unmap();

    Ok(pixels)
}
