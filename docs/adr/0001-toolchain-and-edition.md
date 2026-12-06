# ADR 0001: Toolchain pin and Rust edition
- Status: Accepted
- Date: 2026-12-06

## Context

Architecture.md 4.5 left two things open: the edition ("2021, or 2024 if the
toolchain supports; decide at start") and the `rust-version` pin ("pin at
project start").

Constraints:

- The simulation must be deterministic and its hashes must match across
  macOS (aarch64, x86_64) and Windows (x86_64) in CI (architecture.md 6.2,
  15.4). Compiler version drift is one more source of cross-platform
  divergence, so CI and local builds should use the same compiler.
- The project is greenfield: there is no code to migrate between editions.
- Dependencies set a floor: at the time of writing, `uuid` 1.29 requires
  Rust 1.89, `proptest` 1.12 requires 1.88, `glam` 0.34 requires 1.85.

Options considered:

1. **Edition 2021** — conservative, but every current dependency already
   supports 2024 and there is no legacy code.
2. **Edition 2024** — current edition, fully supported by the pinned
   toolchain; stricter rules (e.g. `unsafe_op_in_unsafe_fn`, `gen` keyword
   reserved) align with the engine's "no `unsafe`" hard rule.
3. **Floating stable toolchain** — no pin; simplest, but local and CI
   compilers can differ, which is exactly what determinism work must avoid.

## Decision

- Toolchain: **Rust 1.100.1** (stable at the time of writing), pinned in
  `rust-toolchain.toml` with the `minimal` profile plus `rustfmt` and
  `clippy`. CI installs exactly this version on all three operating systems.
- Edition: **2024** for every crate in the workspace.
- `rust-version = "1.100"` in `[workspace.package]`.
- Workspace lint `unsafe_code = "forbid"` (not `deny`), so no crate can opt
  back in without changing this decision.

## Consequences

Positive:

- Local and CI builds use the same compiler, so a determinism failure is a
  real bug, not toolchain drift.
- One edition across the workspace; no per-crate exceptions to explain.

Negative:

- The pin must be bumped deliberately. `rustup update` will not move it.
- Bumping the pin is a routine source of "works locally, fails in CI" if it
  is done on only one side; the pin file is the single source of truth, so
  this is a one-line change.

Follow-up:

- Revisit when a newer edition is stable, or when a dependency's MSRV
  exceeds the pin.
- `docs/deps.md` records the MSRV floor of each dependency as it is added.
