# ADR 0002: Layer assignment for reserved crates
- Status: Accepted
- Date: 2026-12-06

## Context

The layer table in architecture.md 4.3 lists `gf_core`, `gf_platform`,
`gf_gpu`, `gf_assets`, `gf_cellgrid`, `gf_sim`, `gf_world`, `gf_input`,
`gf_render`, `gf_ui`, `gf_audio`, `gf_app`, `gf_testing`, `gf_editor`,
`tools/*` and `games/*` — but not `gf_net`, `gf_script` or `gf_reflect`.

Those three appear in the repository layout (4.1) and `gf_net` / `gf_script`
are described as "reserved empty crates with doc comments describing intended
boundaries. Do not implement." Milestone 0 requires all crates to exist as a
skeleton, and the layer checker (4.4) must assign a layer to every `gf_*`
workspace crate or fail on an unknown crate.

So the skeleton cannot be created without deciding where the reserved crates
sit. The hard rule is that layer changes need an ADR, hence this record.

Constraints:

- Nothing in the engine depends on `gf_net` or `gf_script` in v1
  (architecture.md 1.3, 6.7).
- `gf_reflect` exists only "if custom" (4.1); decision D16 defaults to
  `bevy_reflect` behind a `gf_world` facade, so `gf_reflect` may never be
  implemented. If it is, its only consumer is that facade in `gf_world` (L3).
- The checker forbids same-layer and upward dependencies, so a reserved crate
  must sit where its *future* consumers are strictly above it.

Options considered:

1. **Do not create the reserved crates yet.** Simplest, and the layer table
   stays untouched. Rejected: milestone 0 explicitly asks for "all crates
   (reserved ones empty)", and an empty placeholder is cheap insurance that
   the boundaries stay visible.
2. **Put all three in L6** (the leaf layer with `gf_testing`, `gf_editor`,
   tools and games). Correct for `gf_net` and `gf_script`, wrong for
   `gf_reflect`: `gf_world` (L3) could not depend on it.
3. **Assign by intended consumer** — `gf_net` and `gf_script` as leaves,
   `gf_reflect` below `gf_world`. Speculates least about internals while
   keeping every future edge legal.

## Decision

| Crate | Layer | Reason |
|-------|-------|--------|
| `gf_net` | L6 | Nothing in the engine depends on it in v1. Only games and tools would. |
| `gf_script` | L6 | Same: gameplay scripting is a game-level concern, and it must never be reachable from the sim. |
| `gf_reflect` | L2 | Its only consumer would be the reflection facade in `gf_world` (L3), so it must sit strictly below L3. It is pure data and derives over `gf_core` (L0), which matches the character of L2. |

Consequences for the checker: the reserved crates are ordinary workspace
members with empty `lib.rs` files and no dependencies. Their layers are in
the checker's table, so a future dependency edge is validated like any other.

The architecture document's layer table (4.3) is updated in the same PR to
list them, marked as reserved.

## Consequences

Positive:

- The skeleton is complete and the layer check has no unknown crates.
- `gf_net` / `gf_script` being L6 leaves makes the "do not implement" rule
  mechanical: any engine crate depending on them fails the layer check.

Negative:

- `gf_reflect` at L2 means `gf_cellgrid` and `gf_sim` (also L2) could not use
  it. That is the intended restriction: reflection is for the world/editor
  path, not for the sim.
- The assignments are provisional. If `gf_net` later needs to be wired into
  `gf_app` (L5), it must move down a layer, which requires a new ADR.

Follow-up:

- Revisit when `gf_net`, `gf_script` or `gf_reflect` is first implemented.
- Until then they contain only doc comments.
