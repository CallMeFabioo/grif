# Grif

Grif records one region on one monitor and saves a local animated GIF. It is a Windows application, with a
first version for macOS. The app ships as a per-user installer and a macOS disk image through [GitHub Releases](https://github.com/CallMeFabioo/grif/releases).

Read [the migration notes](docs/blood-migration.md) first, and run `blood check`, `blood test` and
`blood lint` after changing sources.

## Before editing

Read [FINDINGS.md](FINDINGS.md) before implementing. Sections 1–13 record the original investigation.
Section 14 tracks decisions and gaps in validation. Check current behavior in the source.
See [README.md](README.md) for the user workflow and [PLAN.md](PLAN.md) for scope.

| Task | Start with | Where to check the change |
| --- | --- | --- |
| Calls to the system | `src/native.blood`, `native/grif_win.c`, `native/grif_mac.m` | [Ports](docs/architecture.md#ports), and a build on each system |
| Capture | `src/capture.blood`, `pkg/capture`, `native/` | [Architecture](docs/architecture.md), `tests/desktop` |
| Selection, DPI and overlays | `src/geometry.blood`, `src/selector.blood`, `src/indicator.blood` | Module tests, `tests/desktop`, and a second monitor by hand |
| Recording lifecycle | `src/session.blood`, `src/controller.blood`, `src/app.blood` | `src/controller_tests.blood` |
| Timing, GIF output and cleanup | `src/pipeline.blood`, `src/timeline.blood`, `src/encoder.blood`, `src/output.blood` | `src/pipeline_tests.blood` and `tests/desktop` |
| Tray, windows and preview | `src/app.blood`, `src/tray.blood`, `src/ui_*.blood`, `src/*_view.blood` | `src/ui_view_tests.blood` and `tests/desktop` |
| Settings and CLI | `src/settings.blood`, `src/settings_view.blood`, `src/cli.blood` | [Configuration](docs/configuration.md) and module tests |
| Update checks and installation | `src/update.blood`, `src/update_task.blood`, `src/net.blood` | Signature tests and `release-tool check` |
| CI and test selection | `.github/workflows/ci.yml`, `tests/desktop` | [Test matrix](docs/testing.md#test-matrix) |
| Distribution | `src/release*.blood`, `packaging/` | [Release procedure](docs/releasing.md) |

## Scope and stack

- Released platform: Windows, validated on Windows 11 x64. Do not promise Windows 10 support before testing it.
- First version, decided with the user on 2026-12-23: macOS on Apple Silicon. The whole app runs there except updates, tested on macOS 15 with displays at scale 1. The disk image is signed ad hoc, without an Apple Developer ID; do not promise Retina, notarization or updates. Linux comes later.
- Language: Blood, with every system call behind the ports of `src/native.blood`: `native/grif_win.c` on Windows, `native/grif_mac.m` on macOS. Grif was written in Rust until the tag `v0.6.1`.
- UI: Blood's `pkg/ui` for ordinary windows, and native layered windows for the selector and the recording controls.
- The recording pipeline uses Windows Graphics Capture or ScreenCaptureKit, and Grif's own GIF encoder.
- Do not introduce Electron, Tauri, WebView, a remote backend, or FFmpeg without discussing the need with the user.
- The application must work locally; do not send captures, GIFs, or telemetry to external services without explicit authorization.
- Authorized network use (decided with the user, 2026-12-11): the update check reads the project's GitHub releases over HTTPS (`latest.json`, `latest.json.sig`, the installer), with a switch to turn it off. Do not add other network calls, or send anything in these, without discussing it.
- Installed copies accept only update manifests signed with the release key (`src/update.blood`, `RELEASE_PUBLIC_KEY`). Its secret stays outside the repository; never commit it or weaken the check.

## Blood

- CI pins one release of the compiler. Move it on purpose, and run the desktop tests when you do.
- `package.lock` pins the packages. Change it only with `blood pkg`.
- Give builds that matter a new database (`--db DIR`); see the [migration notes](docs/blood-migration.md#port-notes).

## Architecture and behavior

- Separate UI, session controller, native capture, GIF encoding, and settings persistence.
- Prefer capability-based modules; do not create speculative cross-platform abstractions. A port gets an operation when a system needs it, and a function declares only the ports it uses (`Native` is for `main`, tests and `run_app`).
- Model phases with an explicit enum: idle, selecting, starting, recording, finishing, done, and error. Each variant carries only valid data.
- Prevent simultaneous sessions. Identify sessions in asynchronous responses to ignore late events from previous sessions.
- Keep heavy operations and encoding off the UI thread. Use channels with capacity limits and a byte budget.
- Capture and stopping must not depend on UI redraws or the arrival of the next frame.
- The selector is a focused, topmost overlay, so that it receives Esc. The recording controls never take the focus.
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
- Test windows without a screen in `src/ui_view_tests.blood`; this does not replace the desktop tests for focus, hotkeys, composition, and capture.
- Manually test 100%, 125%, 150%, and 200% scales, a secondary monitor with a negative origin, shortcut conflicts, and repeated sessions.
- Run `blood check`, `blood test` and `blood lint`. Windows CI also builds the installer and starts the program on pull requests and `main`.
- Before tagging or publishing, run the desktop tests with `--input` against the packaged program. They take over the mouse and keyboard. Require zero failures and passing CI. Never upload local screenshots or recordings.
- Changes to monitor selection, DPI, overlay placement or native capture also need a run by hand on a second monitor.
- Report exactly what ran, what passed, and what is blocked. Never present a passing check as a successful build or graphical test.
- Keep changes small and do not change files or dependencies outside the authorized scope.
