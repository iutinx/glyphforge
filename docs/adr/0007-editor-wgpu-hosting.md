# ADR 0007: In-tree `wgpu 31` `egui` painter and `sandbox -> gf_editor` L6 exception

- Status: Accepted
- Date: 2026-12-13

## Context

1. **Spike S5 / `egui-wgpu` version mismatch:** `docs/architecture.md` §13.3 assumed `eframe` + `egui_wgpu` would share a `wgpu` `Device`/`Queue` with the engine. At M7 start, `egui 0.38.0`, `egui-winit 0.38.0`, and `egui_dock 0.23.0` match our `winit 0.30.13` and Rust 2024 pins, but `egui-wgpu 0.38.0` requires `wgpu ^30.0` while the workspace uses `wgpu 31.0.1`.
2. **Decision D11 / Layer 6 exception:** `docs/architecture.md` §13.2 links `gf_editor` into a game binary behind an optional Cargo feature (`cargo run -p sandbox --features editor`). However, `tools/gf_cli/src/layering.rs` classifies both `gf_editor` (`LAYER_TABLE`) and `games/*` (`LEAF_LAYER`) as Layer 6 and rejects same-layer edges unless listed in `EXCEPTIONS` with an ADR.

## Decision

1. **`gf_editor` owns an in-tree `wgpu 31.0.1` `egui` painter (`EguiWgpuRenderer`):**
   - Depend on `egui = "0.38.0"`, `egui-winit = "0.38.0"`, and `egui_dock = "0.23.0"` — **not** `eframe` or `egui-wgpu`.
   - `gf_editor` drives the `winit` window via `gf_gpu::GpuContext` + `gf_gpu::GpuSurface` and renders `egui::ClippedPrimitive` meshes through `gf_gpu::ShaderLibrary` (`naga`-validated WGSL) and `PipelineCache`.
   - Engine offscreen targets (`gf_render::Offscreen::new_sampled`) are bound zero-copy into `egui` panels via `EguiWgpuRenderer::register_native_texture`.
2. **Layering exceptions `("sandbox", "gf_editor")` and `("vertical_slice", "gf_editor")`:**
   - Add `("sandbox", "gf_editor")` and `("vertical_slice", "gf_editor")` to `EXCEPTIONS` in `tools/gf_cli/src/layering.rs` and `docs/architecture.md` §4.3 so games can link `gf_editor` behind `--features editor` (with `egui*` remaining completely absent from default game builds).

## Consequences

- **Positive:** Workspace stays on `wgpu 31.0.1`; `wgpu`/`egui` upgrades are no longer blocked on third-party `egui-wgpu` releases; zero-copy offscreen viewport rendering works identically on Metal, DX12, and Vulkan.
- **Negative:** `gf_editor` maintains ~300 lines of `EguiWgpuRenderer` + `egui.wgsl` instead of calling `egui_wgpu::Renderer`.
- **Enforcement:** `deny.toml` restricts `egui`, `egui-winit`, and `egui_dock` to `gf_editor`; `cargo tree -p sandbox` (without `--features editor`) must remain free of `egui*`.
