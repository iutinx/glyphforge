//! wgpu wrapper: context, surfaces, resources, shaders, profiling.
//!
//! Layer L1 (docs/architecture.md section 4.3).
//!
//! Owns: the wgpu instance/adapter/device/queue wrapper, surface management
//! with resize and loss recovery, buffer and texture helpers, the pipeline
//! cache, WGSL loading with include preprocessing and validation, GPU
//! timestamp queries, and a headless context for tests.
//!
//! Exposes: `GpuContext`, `GpuTexture`, `GpuBuffer`, `PipelineCache`,
//! `ShaderLibrary`, `GpuProfiler`.
//!
//! Must not: know about cells, glyphs, ECS or assets. It takes bytes and
//! descriptors.
