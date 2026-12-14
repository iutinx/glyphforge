# Spike S7 — Toolchain and Packaging Proof

**Status:** Settled (2026-12-13)  
**Target:** `docs/architecture.md` §14, §18 (S7)

## Question

Can we build, bundle, and package a native Glyphforge binary with packed assets (`assets.gfpack`) for macOS (`.app` + `.zip`) and Windows (`.zip` with static CRT) via CI?

## Findings & Design

1. **In-tree `gf_cli package` subcommand (`tools/gf_cli/src/package.rs`):**
   - Avoids external packager version churn while supporting both macOS `.app` bundle layout (`Contents/MacOS/<bin>`, `Contents/Resources/assets.gfpack`, `Contents/Info.plist`, `codesign`, `ditto`) and Windows portable staging + `.zip` (`Compress-Archive`).
   - Uses conditional signing: when `APPLE_SIGN_IDENTITY` is set in CI secrets, `codesign --options runtime` signs with the Developer ID certificate; otherwise it falls back to ad-hoc signing (`-`) so PRs and local builds still produce runnable `.app` bundles.
2. **Windows static CRT:**
   - Release CI builds `x86_64-pc-windows-msvc` with `RUSTFLAGS="-C target-feature=+crt-static"` so the portable `.zip` runs on clean Windows machines without requiring a separate VC++ redistributable.
3. **Asset bundling:**
   - `gf_assetc build <project> --out <dir>` produces `assets.gfpack` (`GFARCH01`), which is copied into the bundle's `Resources/` (macOS) or root directory (Windows).

## Outcome

Spike S7 is implemented in `gf_cli package` and wired into `.github/workflows/ci.yml` (`build-release` tag job).
