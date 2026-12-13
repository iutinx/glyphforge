# Spike S5: Hosting the engine inside `egui` on `wgpu`

- Status: Done
- Date: 2026-12-13

## Question

Does `eframe`/`egui` share a `wgpu` device with the engine and display an offscreen render target inside a resizable panel on macOS and Windows?

## Investigation

1. Our workspace is pinned to `wgpu = "31.0.1"`, `naga = "31.0.1"`, and `winit = "0.30.13"` (Rust edition 2024).
2. On crates.io (checked 2026-12-13), the latest `egui` (`0.38.0`), `egui-winit` (`0.38.0`), and `egui_dock` (`0.23.0`) target `winit 0.30` and Rust 2024 directly, **but `egui-wgpu 0.38.0` is still pinned to `wgpu ^30.0`**.
3. Rather than downgrading the entire engine's `wgpu`/`naga` stack from `31.0.1` to `30.x` (or taking a forbidden git dependency), `gf_editor` implements a ~300-line in-tree `EguiWgpuRenderer` directly on `gf_gpu::GpuContext` (`wgpu 31.0.1`) and `gf_gpu::ShaderLibrary`.

## Verification

`gf_editor::renderer::tests::offscreen_scene_texture_renders_inside_egui_panel_and_resizes` creates a headless `GpuContext`, draws an offscreen `gf_render::Offscreen::new_sampled` texture, registers it zero-copy via `EguiWgpuRenderer::register_native_texture`, renders an `egui::CentralPanel` at `320×240`, resizes both the panel and offscreen target to `480×320`, and reads back the expected scene pixels with zero `wgpu` validation errors.

## Verdict

**Pass (with in-tree `wgpu 31` `egui` painter).** Zero-copy offscreen texture sharing works cleanly on the engine's `GpuContext`, and eliminating `egui-wgpu` / `eframe` permanently removes the `wgpu`/`egui` version-coupling risk recorded in `docs/architecture.md` §13.3. Recorded in [ADR 0007](0007-editor-wgpu-hosting.md).
