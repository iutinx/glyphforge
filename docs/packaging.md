# Packaging and release runbook

How a release of a Glyphforge game is built, signed, and verified
(docs/architecture.md 14). The CI release job (`build-release`, on tags)
runs `gf_assetc build` + `gf_cli package` on both platforms; the parts CI
cannot do — signing with real certificates, and playing on real hardware —
are the steps below.

## The artifacts

| Platform | Artifact | Built by |
|---|---|---|
| macOS | `<game>-macos.zip` containing the `.app` | `gf_cli package --platform mac` |
| Windows | `<game>-windows-x64.zip` (portable, static CRT) | `gf_cli package --platform win` |

Both carry the packed assets (`assets.gfpack`) beside the binary.

## macOS: sign, notarize, staple

`gf_cli package` signs the bundle automatically:

- Without `APPLE_SIGN_IDENTITY` (or set to `-`) the bundle is **ad-hoc
  signed** — it runs on the machine that built it, and nowhere else.
- With `APPLE_SIGN_IDENTITY="Developer ID Application: <name>"` the bundle
  is signed with the hardened runtime.

Notarization runs automatically after signing, when the submitter's
credentials are in the environment (either form works):

```sh
export APPLE_SIGN_IDENTITY="Developer ID Application: <name>"
export APPLE_NOTARY_PROFILE="gf-notary"          # from xcrun notarytool store-credentials
# — or —
export APPLE_ID="you@example.com" APPLE_PASSWORD="app-specific-password"
export APPLE_TEAM_ID="XXXXXXXXXX"                # optional

cargo run -p gf_cli -- package --name vertical_slice --platform mac
```

The tool submits the zip with `xcrun notarytool submit --wait`, staples
the ticket into the bundle with `xcrun stapler staple`, and zips the
stapled bundle over the artifact. A failed submission or staple is a hard
error: an artifact that was meant to be notarized must not ship silently.
Without credentials the tool says "signed but not notarized" and finishes —
Gatekeeper will warn a user who runs that build.

Manual check before upload:

```sh
codesign -dv --verbose=2 Glyphforge.app          # Authority=Developer ID Application, flagsruntime
spctl -a -t run Glyphforge.app                   # accepted
xcrun stapler validate Glyphforge.app            # the staple is there
```

## Windows: real-machine playtest checklist

CI builds the portable zip (static CRT, so no redistributable is needed)
on `windows-latest` and runs the test matrix on a software adapter. What
CI cannot see is a real machine. Before calling a release done, run the
downloaded zip on real Windows hardware and work through this list:

1. **Download, not build**: fetch the CI artifact on the machine; the
   SmartScreen warning on an unsigned build is expected — "More info →
   Run anyway" works, and reputation accrues to a signed build.
2. **First run on DX12**: the window opens, the adapter log line names
   DirectX 12, and the world renders (the layering looks the same as on
   macOS, bar adapter differences).
3. **`--backend vulkan`** also opens and renders (the fallback path).
4. **Per-monitor DPI**: move the window between a 100% and a 200% monitor
   — the cells scale, the text stays sharp, the UI stays readable.
5. **Fullscreen cycle** from the in-game settings screen: windowed →
   borderless → exclusive → back; the mouse does not escape borderless.
6. **Gamepad**: plug in an Xbox pad after launch (hot-plug) — prompts
   switch to the pad glyphs; navigate the pause menu and the settings
   screen with it; unplug and use the keyboard again.
7. **Settings persistence**: change a setting, quit, relaunch — it stuck
   (`%APPDATA%\glyphforge_vertical_slice\settings.gfx.ron`).
8. **Save/load**: save from the pause menu, quit, relaunch, load.
9. **Crash log**: on a debug build run `vertical_slice --crash-test` —
   a log appears in `%APPDATA%\glyphforge_vertical_slice\logs\`.
10. **A stranger test**: hand the zip to someone else for 10 minutes and
    watch (the acceptance of milestone 8).

Record the run (date, Windows version, GPU, what failed) in
`docs/progress.md`.

## Steam (open question O10)

Deferred. The architecture keeps the door open (a `steamworks` feature
flag; cloud saves map onto the user save directory), and no code carries
it until the author decides the game ships on Steam.
