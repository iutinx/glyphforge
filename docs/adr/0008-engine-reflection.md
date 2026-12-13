# ADR 0008: Engine-owned reflection (`gf_reflect` L2 + `gf_world::reflect` L3)

- Status: Accepted
- Date: 2026-12-13

## Context

`docs/architecture.md` §13.6 (Decision D16, Open Question O6) left the choice of component reflection for the M7 Editor Inspector between `bevy_reflect` (wrapped behind `gf_world::reflect`) and a custom `gf_reflect` crate (reserved at L2 by ADR 0002).

- `bevy_reflect 0.20.1` is already pulled transitively by `bevy_ecs 0.20.1`, but using its derive macro across engine/game crates requires `bevy_reflect` in their manifests (the same macro-leakage friction noted for `bevy_ecs` in `docs/progress.md`), and its `Reflect` model has no native awareness of fixed-point `Vec2Fx` display scaling or Glyphforge inspector metadata (`min`/`max`/`step`, `unit`, `readonly`, `hidden`, `affects_sim`).

## Decision

Implement the reserved **`crates/gf_reflect`** (L2, depending only on `gf_core` and `thiserror`) and **`crates/gf_world/src/reflect.rs`** (L3):

1. `gf_reflect` defines `ReflectValue` (natively covering `Vec2Fx`, `Rgba8`, `AssetId`, `SimId`, `Option<SimId>`, unit enums, and structs), `FieldAttrs`, `FieldInfo`, `TypeInfo`, `Reflect`, and declarative macros (`impl_reflect_struct!`, `impl_reflect_unit_enum!`).
2. `gf_world::reflect::TypeRegistry` (inserted by default in `gf_app::App::new()` and extendable via `App::register_component::<C>()`) inspects entities deterministically by component name and applies single-field updates for the editor's `CommandStack`.

## Consequences

- **Positive:** Zero new external dependencies; L0–L2 remain free of `bevy_*` crates; `Vec2Fx` and `affects_sim` badges work natively in the Inspector.
- **Negative:** Custom types that opt into the Inspector write a short `impl_reflect_struct!` block instead of `#[derive(Reflect)]` (a proc-macro can be layered over the same `Reflect` trait later if desired).
- **Resolves:** Decision D16 and Open Question O6 (`docs/architecture.md` §2, §13.6, §20).
