# Testing Grif

Use PowerShell from the repository root. Start with the [test matrix](#test-matrix).
[CI](../.github/workflows/ci.yml) checks both versions: the Rust checks, both Tear models and a release
build, and for Blood the commands below, the installer and a start of the built program. Only the local native suite drives a real Windows desktop.

## Blood version

Run these for any change in `src/*.blood`, `native/` or `package.blood`.

```powershell
blood check
blood test
blood lint
.\scripts\smoke-test.ps1 -Exe grif-blood.exe
```

The last one starts a built program, waits for its Settings window and closes it.

`blood lint` exits 1 because of `unwired_export` warnings and style advice. Any other warning is a
regression, and CI fails on it. The tests
use synthetic frames, folders of their own and windows without a screen. They do not replace a native run:
the end-to-end suite below drives only the Rust build, so check a Blood build by hand on a real desktop.

## Required checks

These are the checks used by Windows CI. They cover the Rust version.

```powershell
cargo fmt --all -- --check
cargo check --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

`cargo test --locked` covers the state machine, geometry and coordinate conversion, timeline duration, queue limits, output files, GIF encoding and decoding, settings and headless Rune interactions, update manifests, and Tear property tests.

## Visual snapshots

The snapshot example uses Rune's real renderer. Set `GRIF_SNAP` to `settings`, `files`, `demo`, `profiles`, `about`, `about-update`, `result`, `actions`, `editor`, `optimize` or `failed`.

```powershell
$env:GRIF_SNAP = "about"
New-Item -ItemType Directory -Force proof/ui | Out-Null
cargo run --locked --example snap -- --snap proof/ui/about.png
```

The `proof` directory is local test output. Do not commit it or upload screenshots from a personal desktop.

## GIF benchmark

Run `cargo run --locked --example bench_gif` for a synthetic comparison of full-frame encoding
and changed rectangles. It measures byte size and RGB error on text with a cursor, a gradient
with a cursor and a continuously changing gradient. It uses no desktop pixels.

## Icon verification

The tray and About icons use the drawing in `src/icon.rs`. The same drawing produces `assets/grif.ico`.

```powershell
$env:GRIF_WRITE_ICO = "1"
cargo test --locked icon
Remove-Item Env:GRIF_WRITE_ICO
```

Run this after changing the icon drawing. This rewrites the committed ICO and checks the embedded sizes. If the artwork changes, refresh the 128 px PNG in `docs/grif.png` from the ICO as well.

## Tear model tests

CI installs [Tear CLI 0.3.1](https://github.com/anomalyco/tear/releases/tag/v0.3.1) from the pinned Windows release asset [tear-0.3.1-x86_64-pc-windows-msvc.tar.gz](https://github.com/anomalyco/tear/releases/download/v0.3.1/tear-0.3.1-x86_64-pc-windows-msvc.tar.gz). It verifies this SHA-256 before adding the extracted folder to `PATH`.

The following PowerShell block follows the CI pin and updates `PATH` for the current session.

```powershell
$tearVersion = "0.3.1"
$tearArchive = "tear-0.3.1-x86_64-pc-windows-msvc.tar.gz"
$tearSha256 = "f5ed93465fff01d8d3cae553d5777047f1b65674e38fb05ba70c96ad769217fc"
$tearDir = Join-Path $env:TEMP "grif-tear-$tearVersion"
$tearArchivePath = Join-Path $tearDir $tearArchive
$tearUrl = "https://github.com/anomalyco/tear/releases/download/v$tearVersion/$tearArchive"

New-Item -ItemType Directory -Force -Path $tearDir | Out-Null
Invoke-WebRequest -Uri $tearUrl -OutFile $tearArchivePath
$tearActual = (Get-FileHash -Algorithm SHA256 -LiteralPath $tearArchivePath).Hash.ToLowerInvariant()
if ($tearActual -ne $tearSha256) {
    throw "Tear archive hash mismatch: expected $tearSha256, got $tearActual"
}

tar -xzf $tearArchivePath -C $tearDir --strip-components=1
$tearExe = Join-Path $tearDir "tear.exe"
if (-not (Test-Path -LiteralPath $tearExe -PathType Leaf)) {
    throw "The verified Tear archive did not contain $tearExe"
}
$env:Path = "$tearDir;$env:Path"
tear --version
```

Build the real model hosts and run both models with the same 2,000-run count used by CI.

```powershell
cargo build --locked --example tear_controller --example tear_pipeline
tear test --host target\debug\examples\tear_controller.exe --runs 2000
tear test --host target\debug\examples\tear_pipeline.exe --runs 2000
```

`tear_controller` holds captures, finalization, and duration-limit responses pending while it drives the real `Controller`. Its invariants cover session ownership, late events, capture lifetime, and selector, indicator, and result consistency.

`tear_pipeline` drives the real `Pipeline` with synthetic frames and controlled encoder progress. It covers changing and repeated content, long static stretches, full bounded queues, Stop, cancel, write failures, deleted folders, and names already in use. Each generated GIF is decoded to check duration through Stop, frame order, publication rules, cleanup, and byte and frame limits.

The in-process Tear properties add coverage for negative monitor origins, scales from 100% through 200%, reversed drags, selector reuse across sessions, indicator placement, and signed update manifests.

When Tear reports a `tpbt1_...` replay token, replay it against the same host.

```powershell
$tearReplayToken = "tpbt1_paste-the-token-here"
tear test --host target\debug\examples\tear_pipeline.exe --replay $tearReplayToken
```

Tear failures and replay data live under `.tear-failures`, which is ignored by Git. Keep the token, seed, run count, and host when reporting a failure. `PBT_SEED`, `PBT_MAX_RUNS`, and `PBT_REPLAY` can control property-test runs.

## Native Windows end-to-end test

The E2E example drives the application with `SendInput` over a fixture window with known colors. It decodes each GIF and checks dimensions, color segments, duration, static pauses, control exclusion, click-through behavior, temporary-file cleanup, unique names, repeated sessions, memory growth, and the Settings flow. It also checks native window selection, countdown cancellation, favorite geometry, masks through zoom, pause and resume, repeating a masked region, saving a 2× edited copy, and an explicit ten-second replay save.

**This test takes over the mouse and keyboard for about two minutes.** Quit other Grif instances
from the tray before starting and leave the desktop idle during the test. If another copy is
running, the harness exits with code 2 before sending input. Exit code 1 means a test failed.

To exercise the debug build, run the following commands.

```powershell
cargo build --locked
cargo build --locked --examples
target\debug\examples\e2e.exe
```

For release validation, switch the application under test to the release build.

```powershell
cargo build --locked --release
cargo build --locked --examples
target\debug\examples\e2e.exe --release
```

A connected display that fails a check fails the suite. The main suite runs on the primary display and repeats the Stop and capture-exclusion case on each connected display. A missing secondary display is recorded as a skip. Use the following diagnostic when other displays cannot be used.

```powershell
target\debug\examples\e2e.exe --primary-only
target\debug\examples\e2e.exe --release --primary-only
```

The normal run writes `proof/e2e/REPORT.md`. The diagnostic run writes `proof/e2e-primary/` and leaves the normal report untouched. A successful release run ends with `**Result: 0 failure(s).**` and includes `Build under test: **release**`.

### What the two GIFs show

[`demo.gif`](demo.gif) is the 480 × 320 output of Grif recording the [color fixture](../examples/fixture.rs)
in a native test. The 5.77-second GIF preserves the final pause and excludes the selector and recording controls.

![Native recording of the color fixture](demo.gif)

The [README walkthrough](walkthrough.gif) is an illustration. It combines a fictional checklist
with Rune renders of Grif's selector, recording indicator and result window. Grif's pipeline
encoded the four-second checklist animation inside the preview. The surrounding illustration
shows controls that Grif excludes from recordings.

## Test matrix

| Change area | Required evidence |
| --- | --- |
| Session flow in `src/session.rs` or `src/controller.rs`, with no `Backend` trait change | `cargo test --locked` and the 2,000-run `tear_controller` model |
| Capture or GIF path in `src/capture.rs`, `src/pipeline.rs`, `src/timeline.rs`, `src/encoder.rs`, or `src/output.rs` | `cargo test --locked`, the 2,000-run `tear_pipeline` model except for a capture-only change, and the native E2E |
| Windows or input behavior in `src/ui/*`, `src/platform.rs`, the shortcut, the tray, or the `Shell` in `src/app.rs` | `cargo test --locked` and the native E2E. Add `tear_controller` when the `Backend` trait changes |
| Rune, `windows-capture`, or another dependency used by these layers | `cargo test --locked`, both Tear models, and the native E2E |
| Icon drawing or `assets/grif.ico` | The icon command above and the relevant checks above |
| Documentation, packaging scripts, or in-process tests only | The relevant checks. Native E2E and Tear hosts are optional unless the change affects their behavior |
| A release | Passing CI, both Tear models, and the native E2E against the release binary. Require a successful secondary-display run for monitor, DPI, overlay, or native-capture changes |

## Release gate

Before tagging, packaging, or publishing, all required checks for the change must pass. The release E2E must produce `proof/e2e/REPORT.md` from the release binary with `Result: 0 failure(s).` CI must also pass its formatting, locked check, Clippy, test, two 2,000-run Tear models, and release-build jobs. See [Releasing](releasing.md) for the packaging and publication workflow.
