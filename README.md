# Glyphforge

A native desktop game engine whose games are rendered entirely as text glyphs:
a 2.5D world converted to colored characters on the GPU in real time, with an
ASCII-styled in-game UI. Targets macOS and Windows.

The name is a working title (open question O1 in the architecture document).

## Status

Milestone 1 (Window, GPU, cell grid) is code-complete: the engine opens a
real window and draws a world of cells in it, sixty-five thousand of them at
sixty frames a second. Milestone 0 is code-complete too. **CI has never run**,
so every number is macOS only — see the acceptance table in
[`docs/progress.md`](docs/progress.md).

| Milestone | Scope | State |
|-----------|-------|-------|
| M0 | Workspace, layering enforcement, CI, `gf_core` | code-complete, CI unverified |
| M1 | Window, GPU, cell grid | code-complete: platform layer, GPU context and surface, cell grid, font atlas, present pass, the world of sixty-five thousand cells. Windows and CI unverified |
| M2 | App model, sim, assets | not started |
| M3 | 2.5D scene to G-buffer, lighting | not started |
| M4 | Glyphize v1 | not started |
| M5 | Effects | not started |
| M6 | Game UI toolkit | not started |
| M7 | Editor E1 + E2 | not started |
| M8 | Vertical slice game | not started |

## Read this first

- [`docs/progress.md`](docs/progress.md) — where the project actually stands,
  and what to do next. Read this before anything else.
- [`docs/architecture.md`](docs/architecture.md) — the full design.
- [`CLAUDE.md`](CLAUDE.md) — hard rules and workflow for contributors and
  coding agents.
- [`docs/adr/`](docs/adr/) — accepted decisions that change the architecture.
- [`docs/deps.md`](docs/deps.md) — dependency ledger.

## Layout

```
crates/     engine crates, layered L0 (gf_core) .. L6 (gf_editor, gf_testing)
tools/      gf_cli, gf_assetc, gf_fontbake
games/      sandbox (dev playground), vertical_slice (the first real game)
docs/       architecture, ADRs, format schemas
assets/     shared engine assets (added in later milestones)
```

Crates may depend only on strictly lower layers. This is enforced, not
documented: see the layer table in architecture.md 4.3 and the checker in
`tools/gf_cli`.

## Requirements

- Rust 1.100.1 (pinned in `rust-toolchain.toml`; install via
  [rustup](https://rustup.rs) and the pinned toolchain installs itself)
- `cargo-deny` for the dependency policy check: `cargo install cargo-deny --locked`

## Commands

```sh
cargo test --workspace                                  # all tests
cargo clippy --workspace --all-targets -- -D warnings   # lints
cargo fmt --all --check                                 # formatting
cargo run -p gf_cli -- layers                           # layer-rule check
cargo deny check                                        # licenses, bans, advisories
cargo run -p sandbox                                    # dev playground
```

The sandbox exercises the engine by hand:

```sh
cargo run -p sandbox -- --world 256x256 --no-vsync     # a world of 65k cells
cargo run -p sandbox -- --resize-after 1 --resize-to 800x600 --png-window out.png
cargo run -p sandbox -- --png out.png                  # the picture, offscreen
```

## License

Undecided (open question O12). The repository is public, but the engine is a
private project for now (decision D20).
