# Grif

**Record a screen region and turn it into a GIF, directly on Windows.**

Grif (GIF + Rust) stays in the system tray until you need it. Press a global shortcut,
drag over the area you want to capture, interact with your application, and stop.
The GIF is saved locally and opens in an animated preview, ready to copy or share.
Use it for short bug reports, UI demonstrations, and quick how-to recordings.

Built with Rust and [Rune](https://github.com/anomalyco/rune), Windows Graphics Capture
(`windows-capture`), and the `gif` encoder. No account, upload service, or FFmpeg is required.

## Features

- **Select and record:** Ctrl+Alt+G opens the selector on the cursor's monitor.
- **Keep interacting:** the recording outline does not block clicks inside the selected area.
- **Stop or discard:** use the shortcut or Stop button to save; press Esc to cancel.
- **Preview and share:** play the saved GIF, copy its file, open it, or show it in its folder.
- **Configure locally:** change the shortcut, FPS, cursor capture, and duration limit from the tray.
- **Preserve timing:** static pauses remain in the GIF, including the time before you stop.

The MVP targets **Windows 11 x64**. Capture is limited to one region on one monitor per session.

## Example recording

![GIF recorded by Grif: a test window cycles through solid colors](docs/demo.gif)

This is an actual GIF produced by Grif during a native Windows end-to-end test,
not a mockup. The selected 480 × 320 pixel area contains a test window that changes
color, then stays still. The 5.77-second recording preserves that final pause.
Only the selected content appears in the GIF, without the selector or recording controls.
The fixture source is in [`examples/fixture.rs`](examples/fixture.rs); the full
shortcut → selection → recording → stop flow is exercised by
[`examples/e2e.rs`](examples/e2e.rs).

For a typical recording: start Grif, press **Ctrl+Alt+G**, drag around an application's
UI, demonstrate an interaction, then press **Ctrl+Alt+G** again. Grif saves the GIF and
opens the result window.

## Build and run

Install [Rust through rustup](https://rustup.rs/) and the Visual Studio Build Tools
with **Desktop development with C++** and a Windows SDK. The repository pins its
Rust toolchain in `rust-toolchain.toml`; Cargo downloads the pinned Rune dependencies.

```powershell
git clone https://github.com/CallMeFabioo/grif.git
cd grif
cargo run --release
```

The repository is private, so cloning requires access. After building, you can also
launch `target\release\grif.exe` directly. An installer is not provided yet.

## Usage

```powershell
cargo run --release
```

1. The app stays in the system tray (red icon). Default shortcut: **Ctrl+Alt+G**.
2. Press the shortcut with the cursor on the desired monitor: the screen dims slightly while live content remains visible.
3. Drag to select the area (Esc cancels). Recording starts when you release.
4. While recording, the red area outline and **■ Stop** button remain on screen but outside the GIF;
   mouse clicks still work inside the area. Stop with the same shortcut or the button;
   **Esc** discards the recording without creating a GIF.
5. The result window plays a GIF preview and shows dimensions, duration, and size, with
   **Copy file**, **Open**, and **Show in folder** actions.

GIFs are saved to `%USERPROFILE%\Videos\Grif` as `grif-YYYYMMDD-HHMMSS.gif`
without overwriting. Settings (shortcut, FPS, cursor, maximum duration) are available from the tray menu
→ **Settings…** and saved in `%APPDATA%\Grif\config.json`.

Configuration keys are `shortcut`, `fps`, `cursor`, `output_dir`, `max_duration_secs`,
`max_width`, and `max_height`. Only the current Grif names and paths are supported;
there are no legacy configuration fallbacks or command-line aliases.

Recording without the interface, useful for diagnostics:

```powershell
grif --record-region X,Y,WIDTH,HEIGHT --seconds 3 [--output-dir FOLDER] [--fps 15] [--no-cursor]
```

## Architecture

| Module | Responsibility |
| --- | --- |
| `session` | State machine (idle → selecting → starting → recording → finishing → done/error), with `SessionId` in each asynchronous response |
| `geometry` | Logical points, desktop pixels and monitor pixels; normalization and bounds |
| `timeline` | Timestamps → centisecond delays without accumulated error; static screens last until stopped |
| `pipeline` | Timeline → byte-bounded queue → encoder → temporary file → publication; never blocks capture |
| `encoder` | GIF worker (NeuQuant per frame) |
| `output` | Temporary `.part` file, unique name without overwriting, orphan cleanup |
| `capture` | WGC by `HMONITOR`, cropping in the callback, stop by clock (QPC) rather than a new frame |
| `ui/*` | Selector, indicator (overlay excluded from capture), result with animated preview, and settings |
| `ui/kit` | [Hex](https://github.com/anomalyco/hex)-style components using `rune-kit` and the OpenCode theme |
| `app` | Controller: executes session effects, shortcut, tray, and windows |

## Tests

```powershell
cargo fmt --check
cargo check
cargo clippy --all-targets
cargo test
```

Unit and headless (Rune) tests cover states, coordinates, timeline, queue, files,
encoder (by decoding the generated GIF), and window interactions.

Visual review using Rune's real renderer (settings, result, error; also supports `--theme light`):

```powershell
$env:GRIF_SNAP="result"; cargo run --example snap -- --snap proof/ui/result.png
```

### End-to-end test on real Windows

```powershell
cargo build; cargo build --examples
target\debug\examples\e2e.exe            # or: cargo build --release; ...\e2e.exe --release
```

**This moves the mouse and presses keys for ~1 minute: do not use the computer while it runs.**
It opens a fixture window with known colors, drives the app with `SendInput` (shortcut, drag,
Esc, Stop click, settings), and decodes each GIF to check dimensions, colors, duration, and
absence of unexpected pixels. The report is written to `proof/e2e/REPORT.md` (not tracked by Git).

## Known limitations

- One region within a single monitor per session; the selector opens on the cursor's monitor.
- Tested on Windows 11 x64 with two 1920×1080 monitors at 100%. Other scales need manual testing.
- Indicator exclusion depends on `WDA_EXCLUDEFROMCAPTURE` (Windows 10 2004+), which is not a
  security boundary.
- "Copy file" copies the file; pasting it as an animated GIF depends on the destination app.
