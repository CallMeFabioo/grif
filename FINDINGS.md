# Technical investigation — Grif

> **Reading guide** — Sections 1–13 preserve the original investigation, including proposals and
> limitations at the time. Grif was written in Rust until 0.6.1: file names ending in `.rs`, Rune and Cargo
> refer to that version, which is at the tag `v0.6.1`. It is now in
> [Blood](docs/blood-migration.md). For current behavior, start with [decision status](#14-decision-status),
> [architecture](docs/architecture.md) and [test coverage](docs/testing.md).

## 1. Objective

Build a Windows application in Rust with a Rune UI that allows users to:

1. Trigger a configurable global shortcut.
2. Select a screen region with click and drag.
3. Record what happens inside that region.
4. Stop using the shortcut or a visible control.
5. Get a GIF ready to save or share.

The application is named **Grif** (GIF + Rust), chosen on November 13, 2026.

## 2. Investigation basis and limitations

- Date: November 10, 2026.
- Repository consulted: `https://github.com/anomalyco/rune`.
- Local clone: `../rune`.
- Branch: `dev`.
- Commit observed: `29aacb6` — `Restore the enclosing scene clock on unwind`.
- The repository had no local changes before or after the investigation.
- Reviewed Rune source code, examples, manifests, documentation, and changelog, as well as documentation for candidate libraries and Microsoft APIs.
- No prototype, library integration, or graphical tests were implemented. Feasibility is an analytical conclusion, not a runtime validation.
- This folder initially contained only this file and `AGENTS.md`.

Versions mentioned below are those consulted on that date. Exact revisions and compatibility must be confirmed when creating the manifest.

## 3. Main conclusion

**The proposal is feasible with Rust + Rune, but Rune is the UI and native-shell framework, not the screen capture or GIF export mechanism.**

Recommended stack for the first proof of concept:

| Layer | Proposed technology | Status |
| --- | --- | --- |
| UI and shell | Rune | APIs verified in source; local runtime validation pending |
| Components | rune-kit | Includes a shortcut registration component |
| Windows capture | windows-capture 2.0.1 | Documentation reviewed; integration pending |
| GIF encoding | gif 0.14.2 | Documentation reviewed; integration pending |
| Settings | Local file, for example JSON with serde | Proposal, not an implemented decision |

No initial need was identified for a Rune fork, remote backend, WebView, or FFmpeg.

## 4. Existing Rune capabilities

All paths in this section are relative to `../rune`.

### 4.1 Global shortcuts

The Windows backend uses `RegisterHotKey` on a message-only window owned by the event-loop thread. The `MOD_NOREPEAT` option prevents repeated triggers while the key combination is held.

Available features:

- builder `App::global_shortcut`;
- runtime registration with `AppHandle::register_shortcut`;
- removal with `unregister_shortcut`;
- handling for conflicts and invalid combinations;
- virtual registration for headless tests;
- `rune_kit::ShortcutRecorder` and `ShortcutRecorderState` for user-configured shortcuts.

Combinations reserved by Windows may fail. The system does not guarantee that it can identify which other application owns a shortcut. The code maps the physical key to a virtual key using the current layout and recommends registering again when the layout changes.

References:

- `crates/rune/src/shortcuts/windows.rs`
- `crates/rune/src/shortcuts/mod.rs`
- `crates/rune/src/shortcuts/README.md`

### 4.2 Windowless process and system tray

`App::windowless()` allows starting without a window and keeps the application alive. `keep_running()` allows the host to remain active when a window closes.

Rune provides `Tray`, `TraySpec`, `TrayIcon`, `TrayItem`, and `TrayEvent`. The Windows backend uses `Shell_NotifyIcon` on its own thread. The tray callback should be short and forward actions to the controller/UI.

There is no need to add another tray or hotkey library before testing the existing APIs.

References:

- `crates/rune/src/app.rs`
- `crates/rune/src/tray.rs`
- `crates/rune/src/tray/win32.rs`

### 4.3 Windows, monitors, and dragging

Independent windows, including windows with different state types, are supported in the same event loop. Options include transparency, borderless mode, topmost placement, initial visibility, physical position, and size.

`Display` provides position, size, scale, and native identity. On Windows, the identity contains the `HMONITOR`.

`Drag` events include `Down`, `Move`, and `Up` phases, local positions, cancellation, and access to the physical desktop point through `screen_point()` when available.

The selection itself still needs to be built: normalized rectangle, outer dark mask, dimensions, and confirmation/cancellation.

References:

- `crates/rune/src/window/spec.rs`
- `crates/rune/src/window/handle.rs`
- `crates/rune/src/el/handlers.rs`
- `examples/overlay/src/main.rs`
- `examples/launcher/src/main.rs`

### 4.4 Overlays and capture exclusion

Options include display selection, fullscreen or rectangular placement, click-through, interactive regions, and capture exclusion.

On Windows, overlays use styles such as `WS_EX_NOACTIVATE`, `WS_EX_TOOLWINDOW`, and `WS_EX_TOPMOST`. Exclusion uses `SetWindowDisplayAffinity` with `WDA_EXCLUDEFROMCAPTURE`.

The support status distinguishes an accepted request from guaranteed exclusion. Test the captured file, not only the API return value.

References:

- `crates/rune/src/overlay/options.rs`
- `crates/rune/src/overlay/lifetime.rs`
- `crates/rune/src/platform/win32.rs`

### 4.5 Files, clipboard, and UI testing

- The `native-file-dialog` feature provides native Windows dialogs through rfd, including save dialogs.
- `ClipboardContent::with_files` can copy a list of files. This does not guarantee that every application accepts a pasted animated GIF.
- The headless runtime can simulate input, render PNGs, and inspect elements.

References:

- `crates/rune/src/file_dialog.rs`
- `crates/rune/src/clipboard/content.rs`
- `crates/rune/src/clipboard/tx.rs`
- `examples/hello/src/main.rs`

## 5. Similar features that do not solve capture

### `--video` export

Rune can export its own rendered frames for demos and tests. This does not capture the desktop or other applications.

The reviewed code accepts MP4, MOV, and WebM and uses an FFmpeg process. GIF is not a supported container in this tool.

Reference: `crates/rune/src/tooling/record.rs`.

### `Recorder`

This is a microphone recorder, not a screen recorder. The documented native implementation is for macOS; the documentation says recording is unsupported on Windows.

### `Player`

The documented native video/audio playback is also for macOS. On other platforms, the API reports unsupported. Do not plan Windows preview on the assumption that `Player` will play the result.

For a future animated preview, one option is to decode the GIF and feed `rune::Pixels` with the frame matching the playback clock. Decoding, frame disposal, and cache limits will be the application's responsibility.

General reference: `crates/rune/README.md`, Pixels, Player, and Recorder sections.

## 6. Complementary libraries

### 6.1 windows-capture

Version reviewed: **2.0.1**. License: **MIT**.

The library provides Windows Graphics Capture and DXGI Desktop Duplication support. Its API documents monitor/window capture, cursor capture, timestamps, and pixel extraction.

Relevant points:

- `Monitor::from_raw_hmonitor` can associate capture with the monitor identified by Rune.
- `Frame::buffer_crop(start_x, start_y, end_x, end_y)` can extract the crop.
- `Frame::timestamp` can preserve recording time.
- The update frequency does not guarantee a constant FPS.
- `Frame` is neither `Send` nor `Sync`. Do not send it directly to another worker.
- The example's blocking start API must not run on the UI thread. Choose a compatible execution and control mode, and validate external stopping.

**Privacy and architecture limitation:** the monitor is the capture source; the selected rectangle is extracted from each frame. Only the crop should proceed to storage/encoding. Do not claim that the operating system captures only the rectangle.

Start with Windows Graphics Capture. Consider DXGI only after testing a concrete limitation, not as a required second MVP backend.

Sources:

- https://docs.rs/windows-capture/2.0.1/windows_capture/
- https://docs.rs/windows-capture/2.0.1/windows_capture/frame/struct.Frame.html
- https://docs.rs/windows-capture/2.0.1/windows_capture/monitor/struct.Monitor.html
- https://github.com/NiiightmareXD/windows-capture

### 6.2 gif

Version reviewed: **0.14.2**. License: **MIT or Apache-2.0**.

Provides a Rust encoder/decoder, repeat control, frames, palettes, and duration handling. It can write to a file without relying on an FFmpeg executable.

This is the recommended initial choice. Quantization, composition/disposal, duration, and optimization strategy still need to be defined.

Source: https://docs.rs/gif/0.14.2/gif/

### 6.3 gifski

Version reviewed: **1.34.0**. License: **AGPL-3.0-or-later**.

This is an alternative focused on animation quality, but adopting it requires evaluating the license and the application's distribution model. It is not the proposed default dependency.

Source: https://docs.rs/gifski/1.34.0/gifski/

## 7. Proposed architecture

```text
Global shortcut / tray
          |
          v
Session controller
          |
          v
Rune selection window
          |
          v
Windows capture + crop
          |
          v
Owned frames with timestamps
          |
          v
Queue bounded by item count and bytes
          |
          v
GIF worker -> temporary file
          |
          v
Finalization -> published file -> result
```

Suggested separation, with no initial need for multiple crates:

| Capability | Responsibility |
| --- | --- |
| Session | State, events, cancellation, and coordination |
| UI | Selector, indicator, settings, and result |
| Windows capture | Monitor, cursor, frames, cropping, and stopping |
| GIF | Quantization, timeline, encoding, and finalization |
| Settings | Shortcut, FPS, limits, and output folder |
| Output | Unique names, temporary files, publication, and cleanup |

The controller should use explicit states:

```text
Idle -> Selecting -> Starting -> Recording -> Finishing -> Done
```

Cancellation and error must have defined transitions. Asynchronous responses carry the session identity so a late response cannot alter a new session.

Do not track time, booleans, and optional handles independently if they allow invalid combinations, such as an idle session with active capture.

## 8. Risks and technical decisions

### 8.1 Selector keyboard input

**Verified:** Rune's non-activatable overlays report `nonactivating_keys: Unsupported` on Windows. `request_keys` processing has macOS/Linux paths, but no Windows path.

**Proposal:** use a normal borderless, topmost window for the selector and request focus. This window receives `Esc`. After confirmation, hide it and use a non-activatable overlay for the recording indicator.

Do not register `Esc` globally for the application's entire lifetime or assume that an overlay's `on_key` will receive it.

References:

- `crates/rune/src/overlay/input.rs`
- `crates/rune/src/overlay/lifetime.rs`
- `crates/rune/src/window/spec.rs`

### 8.2 Transparency, GPU, and DirectComposition

The code requires DX12 with DirectComposition to correctly composite transparent pixels in Windows overlays. Rune selects a compatible adapter and may report unavailability if it cannot create a translucent surface.

Runtime testing is required, especially on laptops with integrated and dedicated GPUs. A Windows build does not prove transparency, focus, or capture exclusion.

References:

- `crates/rune/src/render/translucency.rs`
- `crates/rune/src/overlay/surface.rs`

### 8.3 Coordinates and multiple monitors

Use three explicitly identified coordinate spaces:

1. Logical UI points.
2. Global physical desktop pixels.
3. Physical pixels local to the captured monitor.

Convert the selection to monitor-local pixels before cropping. Preserve negative global origins without scaling them again. Account for boundary rounding, fractional scale, and drags in any direction.

The MVP should let the user choose a monitor, but a region must not span monitors. Cross-monitor capture requires its own composition and synchronization.

The multiple-window documentation describes initial enumeration as a snapshot. Do not assume that a list saved at startup remains valid after a monitor is connected/disconnected or its resolution changes. Validate the monitor when each session starts and handle changes during capture.

### 8.4 Memory and processing

Example of raw memory cost:

```text
800 x 600 pixels x 4 bytes x 15 FPS x 30 seconds
= 864.000.000 bytes
≈ 824 MiB
```

This total excludes GPU textures, intermediate buffers, and encoder overhead.

**Proposal:** encode during capture on a separate worker, keeping only a bounded queue and the frames needed for timing. Finalize and publish on stop.

Define:

- resolution and duration limits;
- queue byte budget;
- behavior when the encoder falls behind;
- whether to reduce FPS/resolution, drop frames in a controlled way, or stop with an error;
- temporary-file cleanup on failure/cancellation.

Do not block capture callbacks or the UI thread indefinitely. If a streaming strategy does not provide adequate quality/performance, consider a bounded disk spool instead of unbounded RAM accumulation.

### 8.5 Timeline and static periods

The absence of a new frame does not mean no time has elapsed. Content that stays still for two seconds should remain for two seconds in the GIF.

Requirements:

- use timestamps and normalize them to the session;
- preserve the interval between the last frame and stop;
- allow stopping on a completely static screen;
- preserve the timeline when dropping frames;
- convert durations to GIF centiseconds without unnecessary accumulated error;
- handle duplicate frames without losing their duration.

A possible strategy is to keep a frame pending until its duration is known, then flush it when the next frame arrives or on stop. This still needs implementation and measurement.

### 8.6 Visual quality

GIF uses a palette of at most 256 colors per table. Gradients, antialiased text, and motion may be affected by quantization, dithering, and palette variations between frames.

Start with correctness and measure quality/file size. Changed-region optimization, a consistent palette, and dithering adjustments can come later; the UI does not provide these capabilities automatically.

15 FPS is a proposed initial setting, not a promise to capture every transient screen change.

### 8.7 Keeping controls out of the GIF

The selector must disappear before frames are stored. The indicator must request exclusion and, when possible, stay outside the selected area.

According to Microsoft, `WDA_EXCLUDEFROMCAPTURE` is supported starting with Windows 10 2004; on earlier versions, it behaves like `WDA_MONITOR`. The API depends on DWM composition and is not a security boundary.

Test the final GIF with controls visible and check that the outline, dark mask, and buttons are absent.

Source: https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowdisplayaffinity

### 8.8 Files and clipboard

Write to a temporary file first, finalize successfully, and only then publish the final name. Avoid overwriting files and define cancellation/cleanup behavior, including when disk space runs out.

Copying an RGBA image to the clipboard does not preserve GIF animation. The first sharing feature should copy the generated file. Paste compatibility will be validated per destination application.

## 9. Proposed MVP

First validation platform: **Windows 11 x64**. Evaluate Windows 10 separately before announcing it as supported.

> Update: the installer now accepts Windows 10 version 2004 (build 19041) or later, x64, in
> addition to Windows 11 x64 (see 14.1). That is permission to install, not validation: Grif has
> still only been run on Windows 11 x64.

Included:

- App resident in the system tray.
- Configurable global shortcut and conflict message.
- Drag selection on one monitor per session.
- Esc to cancel selection.
- Start after releasing the mouse and hiding the selector.
- Stop using the same shortcut or the button.
- 15 FPS as the initial setting, with explicit limits.
- Option to include the cursor.
- GIF automatically saved to a configured folder.
- Result actions to open the file, open its folder, and copy the file.

Outside the first MVP:

- Frame and timeline editor.
- Audio and webcam.
- Selection spanning monitors.
- Upload, accounts, synchronization, or backend.
- MP4/WebM export and other formats.
- macOS/Linux support.

These are scope recommendations, not additional requirements already approved by the user.

## 10. Recommended implementation sequence

### Stage 1 — Prepare dependencies and build

- Create a standalone Cargo project in this folder.
- Pin the full Rune/rune-kit Git revision and a compatible toolchain.
- Confirm the MSVC tools and Windows SDK.
- Fix the reference clone's sparse checkout only if needed to build it locally and after authorization for that change.
- Build a minimal Rune window on Windows.

### Stage 2 — Vertical proof of concept

- Register a shortcut.
- Open a selector on one monitor.
- Confirm/cancel the region.
- Capture a few seconds with the correct crop.
- Stop even without new frames.
- Generate and open a GIF with the correct duration.

This stage should come before an extensive settings panel or visual polish.

### Stage 3 — Robustness

- State machine and session identity.
- Workers, memory limits, and saturation policy.
- Capture/file errors, cancellation, and cleanup.
- Repeated sessions, shortcut changes, and monitor changes.
- Verify control exclusion.

### Stage 4 — Minimum usable product

- Tray and persistent settings.
- Indicator, result, and copy-file action.
- Packaging, icon, and running without a console.
- Evaluate code signing and Windows behavior in distribution.

No schedule estimate was validated in this investigation.

## 11. Validation plan

### Automatable tests

- Session transitions and out-of-order events.
- Coordinate conversion, negative origins, scaling, and reversed drags.
- Invalid-area rejection.
- Synthetic frames, irregular timestamps, and static pauses.
- Final duration, generated GIF reading, and frame composition.
- Queue saturation and memory budget.
- Write failures, cancellation, and file publication.
- UI interactions and states in Rune's headless runtime.

### Native Windows tests

- Shortcut working while another application has focus.
- Shortcut conflict and replacement without losing the previous binding on failure.
- Esc cancelling the selector.
- Transparency and topmost behavior at runtime.
- 100%, 125%, 150%, and 200% scaling.
- Secondary monitor to the left/above, with negative coordinates.
- Cursor included and excluded.
- Static screen for several seconds and immediate stop.
- Controls absent from the final GIF.
- Repeated recordings without persistent memory growth.
- Monitor disconnection, resolution changes, session lock, and graphics device failure.
- Behavior with protected content: report the limitation; do not attempt to bypass it.

## 12. Local blocker found

The Rune clone uses a sparse checkout containing:

```text
crates
examples
themes
```

The root `Cargo.toml` includes the `www/app` member, but its manifest is absent from the checkout.

Command executed:

```powershell
cargo +1.99.0 metadata --no-deps --offline --format-version 1
```

The command failed because it could not read `www/app/Cargo.toml`. This happened before compilation; it does not prove that the code is incompatible with the toolchain used for diagnosis.

Rune's `rust-toolchain.toml` pins **1.99.1**, with Clippy and rustfmt. An initial attempt to inspect the environment with `rustup show` triggered synchronization/download of that toolchain and timed out; this was not treated as build validation.

`cargo check`, `cargo test`, native examples, and capture tests did not complete successfully. No files in the clone were changed.

## 13. Dependency and maintenance

- Keep the application independent of Rune's workspace.
- Use the correct Git source; do not confuse it with another crate named `rune` in the registry.
- Pin Rune and its related crates to the same full `dev` revision.
- Update the revision deliberately and repeat critical native tests.
- The reviewed Rune license is MIT; preserve notices and verify all dependencies included in the build.
- Do not adopt `gifski` without a specific license review.

## 14. Decision status

### 14.1 Implemented and verified

Grif integrates Rune, Windows Graphics Capture through `windows-capture` and the `gif` encoder.
The [native test](docs/testing.md#desktop-tests) exercises the complete path.
The [v0.1.5 release](https://github.com/CallMeFabioo/grif/releases/tag/v0.1.5) is public.

- **Name**: **Grif** (GIF + Rust), chosen on November 13, 2026.
- **Rune revision**: pinned to `29aacb688883a9712bc27175bdafd99fc6edb421` for `rune`, `rune-kit`
  and `rune-theme-opencode` (`Cargo.toml`).
- **Limits**: 60 s maximum duration by default (30/60/120/300 s selectable in Settings, 1–600 s
  accepted in `config.json`), maximum region of 1920×1200 physical pixels, and a capture→encoder
  queue of 8 frames / 64 MiB.
- **Output**: `%USERPROFILE%\Videos\Grif`, named `grif-YYYYMMDD-HHMMSS.gif`, with `-2`, `-3`… suffixes
  when the name already exists. Settings live in `%APPDATA%\Grif\config.json`, with English
  property names and no legacy configuration fallback.
- Quick recording starts when the selector closes. Users can opt into editing the region first,
  a 3 or 5 second countdown, or a replay window of 10, 20 or 30 seconds.
- **Animated preview**: shipped in the MVP, in the result window.
- **Application identity**: the icon is drawn in code (`src/icon.rs`) and generated as a multi-size
  `assets/grif.ico`, embedded with version details in `grif.exe`; the tray's **About Grif…** window
  shows the version, shortcut, configuration file, and GIF folder.
- **Installer**: a per-user Inno Setup package installs to `%LOCALAPPDATA%\Programs\Grif` without
  administrator rights; `grif://quit` closes a running copy before its files are replaced.
- **Minimum Windows version**: the installer accepts Windows 11 x64 and Windows 10 version 2004
  (build 19041) or later, x64 (`MinVersion=10.0.19041`). 2004 is where `WDA_EXCLUDEFROMCAPTURE`
  (section 8.7) and Windows Graphics Capture's `IsCursorCaptureEnabled` arrived. Code audit for
  earlier assumptions: capture asks for `DrawBorderSettings::WithoutBorder` and, where
  `IsBorderRequired` is missing or refused (Windows 10 before build 20348), falls back to
  `Default`, so Windows draws its yellow capture border instead of the capture failing; DPI
  awareness uses `SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2)` (Windows 10 1703+) and
  Rune's frame code checks for builds before 22000 itself. **Runtime validation on Windows 10 has
  not been done.**
- **C runtime**: `.cargo/config.toml` links the MSVC C runtime statically (`+crt-static`), so
  `grif.exe` does not import `VCRUNTIME140.dll` and needs no Visual C++ Redistributable.
- **Settings for a new user**: the first launch (no `config.json` yet) opens Settings; the GIF
  folder can be changed with Rune's native folder dialog (`native-file-dialog`, rfd on Windows);
  **Start with Windows** writes the same `HKCU\...\Run\Grif` value as the installer task.
- **Policy at the limits**: reaching the duration limit stops the recording and publishes the GIF
  normally, so nothing recorded is lost. Losing the monitor during capture fails the session and
  shows the error window with the capture error message.
- **Signed updates** ship through GitHub Releases. Installed copies check after five seconds and
  every six hours by default. Grif verifies the Ed25519 signature before parsing the manifest,
  then checks the downloaded installer's size and SHA-256 before launching it. The update tests
  include a Tear property that rejects altered manifest bytes. See [configuration](docs/configuration.md)
  for the switch, custom feed precedence and local polling interval.
- **Update notification**, decided with the user on December 26, 2026: like Runeshot, Grif announces a
  release found by the automatic check once per run, and keeps that only in memory. The notice waits for
  an active session to end, so it cannot be recorded, and a click opens About. **Check now** does not notify.
- **Moving a ready area**, decided with the user on December 26, 2026: while the outline is amber, before
  Play, a drag that starts inside the area moves it, also to another display, with the same rule as the
  selector. It belongs to the display under the pointer and stays whole there. It keeps its size in physical
  pixels and its masks. Over a gap, or where it does not fit, it stays on the last display with room. A
  recording is still one area on one monitor. The user accepted that the application below gets no clicks
  inside the area while it is ready; a click there does nothing, and clicks outside still reach it. The
  scroll wheel is held back there in the same way, which was not discussed. During a countdown or a
  recording the outline lets every click through and cannot be moved.
  Tests with simulated displays cover the rule. On Windows, desktop tests cover a drag on one display, with
  posted messages and with the real mouse. On macOS, a development build on two displays of 1920 × 1080 at
  scale 1 went through the default flow with posted input, without E: the outline and the bar, read from the
  window server, followed a drag within a display, to the other display and back, stopped at the edge, and
  Esc ended a drag. Play was not pressed there, since that build has no permission to record. This has not
  run on a second monitor on Windows.
- **Selector on every display**, decided with the user on December 26, 2026: the selector covers every
  display at once, up to eight, and a recording is still one region on one monitor. While editing, dragging
  the area or pressing Tab moves it to another display. It keeps its size in physical pixels and its masks.
  It is never resized automatically: where it does not fit, it stays on its display and the selector says so.
  Tests with simulated displays cover this. On macOS 26.7 with two 1920 × 1080 displays at scale 1, a
  development build was driven with real pointer and key events, and the window server reported one
  selector window on each display and the outline of the confirmed area where each drag or Tab should
  leave it. The signed 0.12.0 build then moved an area from the first display to the second there and
  recorded it: the GIF has the area's 640 × 360 pixels. Its content was not compared with the screen.
  Windows has had no run on a second monitor (section 14.3).
- **Upgrade evidence** covers two separate checks. Version 0.1.4 installed 0.1.5 from a local
  folder containing the downloaded public assets. The installed 0.1.5 then queried GitHub and
  reported that it was up to date. A direct upgrade from the public feed needs a newer release.

### 14.2 Capture and editing decisions for 0.6.0

- A favorite saves display geometry, a rectangle and masks together. It must reopen in the
  selector. Only the current process may reuse a live monitor handle without confirmation.
- Masks cover pixels inside the crop before demo effects, replay history or encoding. The
  demo renderer covers the original mask coordinates again after zoom. A mask stays fixed
  relative to the selection and cannot track moving text.
- Capture, pause and replay use one active clock. The replay worker keeps independent
  compressed frames within 64 MiB in addition to the bounded raw queue. Only Save writes a file.
- The changed-region encoder uses Keep disposal and falls back to an opaque full frame if
  quantization maps a visible pixel to the transparent index. The synthetic comparison lives in
  [bench_gif.rs](https://github.com/CallMeFabioo/grif/blob/v0.6.1/examples/bench_gif.rs). At 384 × 216 over 24 frames of 70 ms each, text with a
  moving cursor went from 588,975 to 29,378 bytes and a gradient with a cursor went from
  324,778 to 21,536 bytes. An animated gradient stayed at 327,384 bytes. RGB root mean square
  error decreased in each synthetic scene. These are content-specific measurements.
- Editing and size-limited exports share same-directory, no-replace publication with the
  recording pipeline. The editor resolves the exact source frame for PNG and scrub requests
  even when the preview has coalesced images to stay within its memory budget.

### 14.3 Still pending

- Authenticode signing for setup and `grif.exe`. SmartScreen may warn on the first download.
- A complete upgrade from GitHub on a clean machine, including relaunch and preserved settings.
- Manual validation at 125%, 150% and 200%, with a secondary display at a negative origin, and on
  Windows 10 x64 version 2004 or later. Native evidence so far covers Windows 11 x64 with two
  1920 × 1080 displays at 100%. A primary-only diagnostic ran with both displays connected.
- The selector on every display, and moving an area between displays by drag or Tab, on a real second
  monitor on Windows. On macOS: displays of different sizes or scales, and a display to the left of or
  above the main one.
- Broader real-world quality comparisons, including motion-heavy screens.

See the [roadmap](PLAN.md) for possible improvements and [release procedure](docs/releasing.md)
for the checks to repeat on each candidate.
