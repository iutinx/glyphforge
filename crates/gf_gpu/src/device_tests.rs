//! The parts of the GPU layer that need a real device.
//!
//! These tests are the ones that cannot run on a machine without a GPU, so
//! they are written the way the smoke test in `context` is: a missing
//! adapter is not a failure, anything else is.

#![cfg(test)]

use wgpu::{
    ColorTargetState, ColorWrites, FragmentState, MultisampleState, PrimitiveState, RenderPipeline,
    RenderPipelineDescriptor, ShaderModule, ShaderModuleDescriptor, TextureFormat, TextureUsages,
    VertexState,
};

use crate::cache::{Inputs, PipelineCache};
use crate::config::GpuConfig;
use crate::context::GpuContext;
use crate::shader::{ShaderCaps, validate};

/// A shader that draws a triangle over the whole target.
const TRIANGLE: &str = r"
    @vertex
    fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
        var positions = array<vec2<f32>, 3>(
            vec2<f32>(-1.0, -1.0),
            vec2<f32>(3.0, -1.0),
            vec2<f32>(-1.0, 3.0),
        );
        return vec4<f32>(positions[index], 0.0, 1.0);
    }

    @fragment
    fn fs_main() -> @location(0) vec4<f32> {
        return vec4<f32>(0.2, 0.4, 0.8, 1.0);
    }
";

/// A context, or nothing when the machine has no GPU.
fn context() -> Option<GpuContext> {
    match GpuContext::new(&GpuConfig::default()) {
        Ok(context) => Some(context),
        Err(error) => {
            tracing::warn!(%error, "no GPU on this machine; the test is skipped");
            None
        }
    }
}

/// The capabilities of a device, for shader validation.
fn caps(context: &GpuContext) -> ShaderCaps {
    ShaderCaps::new(context.features(), context.downlevel_flags())
}

/// Builds a render pipeline that draws the triangle.
fn pipeline(context: &GpuContext, module: &ShaderModule) -> RenderPipeline {
    context
        .device()
        .create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("triangle"),
            layout: None,
            vertex: VertexState {
                module,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: PrimitiveState::default(),
            depth_stencil: None,
            multisample: MultisampleState::default(),
            fragment: Some(FragmentState {
                module,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(ColorTargetState {
                    format: TextureFormat::Rgba8Unorm,
                    blend: None,
                    write_mask: ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        })
}

/// A validated shader becomes a module, a pipeline, and a drawn triangle.
#[test]
fn a_validated_shader_becomes_a_drawn_triangle() {
    let Some(context) = context() else {
        return;
    };

    let shader = validate("triangle", TRIANGLE, caps(&context)).expect("the shader is valid");
    let module = context
        .device()
        .create_shader_module(ShaderModuleDescriptor {
            label: Some("triangle"),
            source: shader.source(),
        });
    let pipeline = pipeline(&context, &module);

    // A target to draw into. The surface of a window is not needed to prove
    // that a pipeline draws.
    let target = context.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("target"),
        size: wgpu::Extent3d {
            width: 64,
            height: 64,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: TextureFormat::Rgba8Unorm,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());

    let mut encoder = context
        .device()
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("triangle"),
        });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("triangle"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&pipeline);
        pass.draw(0..3, 0..1);
    }
    context.queue().submit([encoder.finish()]);

    tracing::info!("the triangle was drawn");
}

/// The pipeline cache builds a pipeline once and reuses it.
#[test]
fn the_cache_reuses_a_pipeline() {
    let Some(context) = context() else {
        return;
    };

    let shader = validate("triangle", TRIANGLE, caps(&context)).expect("the shader is valid");
    let module = context
        .device()
        .create_shader_module(ShaderModuleDescriptor {
            label: Some("triangle"),
            source: shader.source(),
        });

    let mut cache: PipelineCache<&str, RenderPipeline> = PipelineCache::new();
    let inputs = Inputs::empty().with_bytes(TRIANGLE.as_bytes());

    cache
        .get_or_build("triangle", inputs, || {
            Ok::<_, crate::GpuError>(pipeline(&context, &module))
        })
        .expect("the pipeline builds");

    // The second call must not build anything: the closure would panic.
    cache
        .get_or_build(
            "triangle",
            inputs,
            || -> Result<RenderPipeline, crate::GpuError> { panic!("the pipeline is reused") },
        )
        .expect("the pipeline is reused");

    assert_eq!(cache.len(), 1);
}

/// The frame timer measures a compute pass as well as a render pass.
///
/// The glyphize is a compute pass, and wgpu keeps the two kinds of
/// timestamp writes apart.
#[test]
fn the_timer_measures_a_compute_pass() {
    let Some(context) = context() else {
        return;
    };
    if !context.supports(wgpu::Features::TIMESTAMP_QUERY) {
        tracing::info!("this device has no timestamp queries; the CPU clock is used");
        return;
    }

    let timer = crate::timing::FrameTimer::new(&context, 2);
    assert!(timer.is_gpu(), "the GPU timestamps are in use");

    // The two kinds of write ask for the same timestamps of the same
    // part, and the same part of the ring.
    let render = timer.writes(0).expect("the first part is measured");
    let compute = timer.compute_writes(0).expect("the first part is measured");
    assert_eq!(
        render.beginning_of_pass_write_index,
        compute.beginning_of_pass_write_index
    );
    assert_eq!(
        render.end_of_pass_write_index,
        compute.end_of_pass_write_index
    );

    // The parts are numbered, and the second one is a different pair of
    // timestamps.
    let second = timer
        .compute_writes(1)
        .expect("the second part is measured");
    assert_ne!(
        second.beginning_of_pass_write_index, compute.beginning_of_pass_write_index,
        "the second part has its own timestamps"
    );

    // A part that is not there is nothing.
    assert!(
        timer.compute_writes(2).is_none(),
        "there are only two parts"
    );
}

/// The frame timer measures the parts of a frame on the GPU.
#[test]
fn the_timer_measures_a_frame() {
    let Some(context) = context() else {
        return;
    };
    if !context.supports(wgpu::Features::TIMESTAMP_QUERY) {
        tracing::info!("this device has no timestamp queries; the CPU clock is used");
        return;
    }

    let shader = validate("triangle", TRIANGLE, caps(&context)).expect("the shader is valid");
    let module = context
        .device()
        .create_shader_module(ShaderModuleDescriptor {
            label: Some("triangle"),
            source: shader.source(),
        });
    let pipeline = pipeline(&context, &module);

    let target = context.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("target"),
        size: wgpu::Extent3d {
            width: 64,
            height: 64,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: TextureFormat::Rgba8Unorm,
        usage: TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());

    let mut timer = crate::timing::FrameTimer::new(&context, 1);
    assert!(timer.is_gpu(), "the GPU timestamps are in use");

    // The reading of a frame is a few frames late: the timer resolves the
    // oldest frame of its ring, so a few frames have to be drawn before
    // there is a reading at all.
    let mut durations = Vec::new();
    for _ in 0..12 {
        let mut encoder =
            context
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("triangle"),
                });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("triangle"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.0,
                            g: 0.0,
                            b: 0.0,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: timer.writes(0),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&pipeline);
            pass.draw(0..3, 0..1);
        }
        context.queue().submit([encoder.finish()]);

        // The samples are read back after the frame has been submitted.
        timer.finish_frame(&context);

        for _ in 0..10 {
            if !timer.durations().is_empty() {
                break;
            }
            let _ = context.device().poll(wgpu::PollType::wait_indefinitely());
        }
        durations = timer.durations();
        if !durations.is_empty() {
            break;
        }
    }
    assert_eq!(durations.len(), 1, "one part was measured");
    assert!(
        durations[0] > std::time::Duration::ZERO,
        "the GPU wrote a timestamp: {:?}",
        durations[0]
    );
    tracing::info!(?durations, "the frame was measured");
}
