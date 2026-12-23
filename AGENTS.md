# Grif

Grif (GIF + Rust) records one region on one Windows monitor and saves a local animated GIF.
The app ships as a per-user installer through [GitHub Releases](https://github.com/CallMeFabioo/grif/releases).

The app has been ported to Blood in `src/*.blood` and `native/grif_win.c`; the packaging script builds
that version. The Rust sources remain until the maintainer removes them, and the rules below about Rust
and Rune apply to them. Read [the migration notes](docs/blood-migration.md) first, and run `blood check`,
`blood test` and `blood lint` after changing Blood sources.

## Before editing

Read [FINDINGS.md](FINDINGS.md) before implementing. Sections 1–13 record the original investigation.
Section 14 tracks decisions and gaps in validation. Check current behavior in the source.
See [README.md](README.md) for the user workflow and [PLAN.md](PLAN.md) for scope.

| Task | Start with | Where to check the change |
| --- | --- | --- |
| Capture on Windows | `src/capture.rs`, `src/platform.rs` | [Architecture](docs/architecture.md), `examples/e2e.rs` |
| Selection, DPI and overlays | `src/geometry.rs`, `src/ui/selector.rs`, `src/ui/indicator.rs` | Module tests and native tests on both displays |
| Recording lifecycle | `src/session.rs`, `src/controller.rs`, `src/app.rs` | `examples/tear_controller.rs` |
| Timing, GIF output and cleanup | `src/pipeline.rs`, `src/timeline.rs`, `src/encoder.rs`, `src/output.rs` | `examples/tear_pipeline.rs` and native capture |
| Tray, windows and preview | `src/app.rs`, `src/ui/` | Rune headless tests, `examples/snap.rs`, native input |
| Settings and CLI | `src/settings.rs`, `src/ui/settings_ui.rs`, `src/cli.rs` | [Configuration](docs/configuration.md) and module tests |
| Update checks and installation | `src/update.rs`, `src/net.rs`, `src/ui/about.rs` | Signature tests and `examples/update_check.rs` |
| CI and test selection | `.github/workflows/ci.yml`, `examples/` | [Test matrix](docs/testing.md#test-matrix) |
| Distribution | `scripts/`, `packaging/windows/grif.iss` | [Release procedure](docs/releasing.md) |

## Scope and stack

- Initial platform: Windows, first validated on Windows 11 x64. Do not promise Windows 10 support before testing it.
- Language: Rust.
- UI: Anomaly's Rune (`https://github.com/anomalyco/rune`), with `rune-kit` when needed.
- The recording pipeline uses `windows-capture` for Windows Graphics Capture and `gif` for encoding.
- Do not introduce Electron, Tauri, WebView, a remote backend, or FFmpeg without discussing the need with the user.
- The application must work locally; do not send captures, GIFs, or telemetry to external services without explicit authorization.
- Authorized network use (decided with the user, 2026-12-11): the update check reads the project's GitHub releases over HTTPS (`latest.json`, `latest.json.sig`, the installer), with a switch to turn it off. Do not add other network calls, or send anything in these, without discussing it.
- Installed copies accept only update manifests signed with the release key (`src/update.rs`, `PUBLIC_KEY`). Its secret stays outside the repository; never commit it or weaken the check.

## Rune dependency

- The reference clone is at `../rune`. Consult it to understand APIs; do not modify it implicitly as part of an application change.
- Keep Rune and related crates on the same fixed Git revision in `Cargo.toml`. Never track a floating branch in production.
- The name `rune` also exists in the crate registry for another project: use the correct Git source.
- Initially avoid a fork or framework changes. If a limitation really blocks the product, present evidence and options before changing the clone.
- The consulted clone is a sparse checkout and its workspace references `www/app`, absent from the initial checkout. Do not confuse this local issue with an application error.

## Architecture and behavior

- Separate UI, session controller, Windows capture, GIF encoding, and settings persistence.
- Prefer capability-based modules; do not create speculative cross-platform abstractions.
- Model phases with an explicit enum: idle, selecting, starting, recording, finishing, done, and error. Each variant carries only valid data.
- Prevent simultaneous sessions. Identify sessions in asynchronous responses to ignore late events from previous sessions.
- Keep heavy operations and encoding off the UI thread. Use channels with capacity limits and a byte budget.
- Capture and stopping must not depend on UI redraws or the arrival of the next frame.
- On Windows, Rune's non-activatable overlays do not receive keyboard focus. Prefer a focused, topmost, borderless normal window for the selector; reserve non-activatable overlays for the recording indicator.
- Hide the selector before persisting frames. Request capture exclusion for the application's controls and verify the actual result.
- Limit the MVP to one region within one monitor per session. Do not implement cross-monitor composition without explicitly expanding scope.

## Coordinates, frames, and memory

- Distinguish logical UI points, global physical desktop pixels, and monitor-local physical pixels.
- Accept negative monitor origins and different scales. Do not scale the monitor's global physical origin.
- Normalize rectangles for any drag direction, clamp to monitor bounds, and reject empty areas.
- Associate the monitor with capture by native identity (`HMONITOR`), not enumeration order or name.
- Crop before storing or encoding; do not persist the entire monitor when the selection covers only part of it.
- Do not send borrowed capture API frames across threads. Extract owned pixels and timestamps, respecting color format and stride.
- Do not accumulate the entire recording as RGBA in RAM. Set limits on resolution, duration, queues, and temporary storage.
- Preserve real duration: static periods, dropped frames, and the interval until the stop command must not speed up the GIF.
- Handle GIF palette reduction, frame duration, and frame disposal/composition explicitly.

## Files, privacy, and licenses

- Write results to a temporary file and publish the final GIF only after successful finalization. Define cleanup and recovery for errors and cancellation.
- Do not overwrite existing recordings without authorization; generate unique names.
- Do not log screen contents or frames. Do not version personal recordings, temporary files, or dumps.
- For copying results, distinguish copying the file from copying a static image. Animated GIF acceptance depends on the destination application.
- Check licenses before adding dependencies. `gifski` was identified as AGPL-licensed and is not the default choice.

## Development and validation

- Keep the complete shortcut-to-GIF workflow working as features change. Follow [Contributing](CONTRIBUTING.md) for setup and [Testing](docs/testing.md) for validation.
- Main criteria: correct selection, Esc cancellation, stopping on a static screen, correct GIF duration, controls outside the recording, and bounded memory.
- Test the state machine, coordinate conversions, timestamps, queue limits, and file failures without relying on real capture.
- Use Rune's headless runtime to test the UI; this does not replace native Windows tests for focus, hotkeys, composition, and capture.
- Manually test 100%, 125%, 150%, and 200% scales, a secondary monitor with a negative origin, shortcut conflicts, and repeated sessions.
- Run `cargo fmt --check`, `cargo check --locked --all-targets`, `cargo clippy --locked --all-targets -- -D warnings` and `cargo test --locked`. Windows CI also runs both Tear models (2000 runs each) and a release build on pushes and pull requests.
- Before tagging, packaging or publishing, run the local Windows E2E against the release build. It takes over the mouse and keyboard. Require zero failures and passing CI before publishing. Never upload local screenshots or recordings.
- One display suffices for the main suite. A missing secondary is a skip. Changes to monitor selection, DPI, overlay placement or native capture also require a successful secondary display test. The diagnostic `--primary-only` run writes a separate report.
- Report exactly what ran, what passed, and what is blocked. Never present static analysis or Cargo metadata as a successful build or graphical test.
- Keep changes small and do not change files or dependencies outside the authorized scope.
