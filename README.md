# Grif

A resident Windows 11 application: a global shortcut opens a region selector; drag to select,
record what happens there, and stop to obtain a GIF. Built with Rust and [Rune](https://github.com/anomalyco/rune),
Windows Graphics Capture (`windows-capture`), and the `gif` encoder. Everything runs locally.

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
cargo fmt --check; cargo clippy --all-targets; cargo test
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
