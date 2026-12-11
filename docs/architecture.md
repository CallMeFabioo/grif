# Grif architecture

Grif is a Windows desktop application that selects one region on one monitor, records that
region, and publishes a local GIF. Rune owns the desktop shell and UI. Windows Graphics Capture
provides monitor frames. The `gif` crate writes the result. The application does not upload
captures or use a remote recording service.

The implementation is validated on Windows 11 x64. The installer accepts Windows 10 version 2004
or later on x64, but the Windows 10 path still needs runtime validation.

## Runtime map

```text
Shortcut or tray action
  → Controller::dispatch → Session::step → effects → Backend
  → selector → Target (HMONITOR, geometry, crop)
  → Windows capture → cropped RGBA frames
  → timeline → bounded queue → GIF worker
  → temporary file → published GIF → animated preview
```

The update path is separate from recording. An installed copy reads a signed feed, downloads a
verified installer, and asks the installer to replace the current copy. See
[`configuration.md`](configuration.md) for feed settings and [`releasing.md`](releasing.md)
for publication.

## Module map

| Module | Responsibility |
| --- | --- |
| [`src/app.rs`](../src/app.rs) | Rune host, tray, global shortcuts, windows, capture worker wiring, settings application, and update polling |
| [`src/controller.rs`](../src/controller.rs) | UI-independent event/effect orchestration and ownership of the active recording |
| [`src/session.rs`](../src/session.rs) | Explicit session phases, events, effects, and `SessionId` checks |
| [`src/geometry.rs`](../src/geometry.rs) | Coordinate spaces, drag normalization, DPI conversion, clamping, and selection limits |
| [`src/ui/selector.rs`](../src/ui/selector.rs) | Focused borderless selector window and Esc cancellation |
| [`src/ui/indicator.rs`](../src/ui/indicator.rs) | Capture-excluded recording outline, timer, and Stop button with click-through outside the button |
| [`src/ui/result.rs`](../src/ui/result.rs) | Saved-file result window, animated preview facts, copy, open, and reveal actions |
| [`src/ui/preview.rs`](../src/ui/preview.rs) | GIF decoding and playback for the result window |
| [`src/ui/settings_ui.rs`](../src/ui/settings_ui.rs) | Settings controls and immediate persistence |
| [`src/ui/about.rs`](../src/ui/about.rs) | Version, configuration paths, update state, and copyable build details |
| [`src/capture.rs`](../src/capture.rs) | Windows Graphics Capture, monitor identity, crop extraction, timestamps, and stop handling |
| [`src/pipeline.rs`](../src/pipeline.rs) | Timeline, backpressure, encoder ownership, finalization, and publication |
| [`src/timeline.rs`](../src/timeline.rs) | Timestamped content to GIF centisecond durations |
| [`src/encoder.rs`](../src/encoder.rs) | Dedicated GIF worker, NeuQuant conversion, and encoding statistics |
| [`src/output.rs`](../src/output.rs) | Temporary files, unique names, atomic publication, and orphan cleanup |
| [`src/settings.rs`](../src/settings.rs) | JSON settings defaults, validation, and atomic save |
| [`src/update.rs`](../src/update.rs) | Feed parsing, Ed25519 verification, installer hashing, and update outcome notes |
| [`src/net.rs`](../src/net.rs) | HTTPS-only WinHTTP requests used by the update subsystem |
| [`src/platform.rs`](../src/platform.rs) | DPI awareness, shell actions, monitor input, and per-user autostart |
| [`src/version.rs`](../src/version.rs) | Package or development label and pinned Rune revision shown in diagnostics |

## Session lifecycle

The usual path is `Idle → Selecting → Starting → Recording → Finishing → Done`.
Cancellation returns the session to `Idle`. A matching `CaptureFailed` during startup or recording,
or `FinishFailed` during finalization, enters `Error` and produces a `ShowError` effect.
The user can dismiss a result or error, or start a new session directly from either state.

1. A registered Rune shortcut or the tray's Record action dispatches `Event::Hotkey`.
2. `Session` allocates a `SessionId` and asks the backend to open the selector. The backend reads
   the cursor position, resolves its `HMONITOR`, and places a full-monitor selector window there.
3. The selector converts a drag from logical UI points to physical pixels local to that monitor.
   It normalizes all drag directions, clamps to the monitor, rejects areas smaller than 8 px on
   either side, and applies `max_width` and `max_height`. Esc or the shortcut cancels selection.
4. Releasing a valid drag sends a `Target` containing the native monitor identity, the geometry
   captured at selection time, and the monitor-local crop. The selector closes before capture.
5. Capture startup runs on a worker after a 150 ms compositor grace period. Startup rechecks the
   same `HMONITOR` and its origin and size. If the geometry changed, startup fails to prevent a
   stale crop.
6. Once capture starts, the controller shows the indicator and arms the duration timer. The
   indicator requests capture exclusion, keeps its Stop button interactive, and lets other mouse
   clicks pass through. Esc becomes a temporary global shortcut that discards the recording.
7. The capture callback validates the crop, obtains the frame timestamp, copies the crop into an
   owned RGBA buffer, forces alpha to opaque, and pushes it to the pipeline. The borrowed capture
   API frame never crosses the callback boundary.
8. The Stop shortcut, Stop button, or duration limit enters `Finishing`. The indicator is hidden,
   and a worker stops capture using the current QPC time. Finalization does not wait for another
   frame, so a static screen keeps its last content until the stop instant.
9. A successful finish publishes the GIF and sends `Finished`. The result window starts preview
   decoding on another worker. A failed capture or finish enters `Phase::Error` and leaves no
   published GIF.

`Controller::capture_ready` accepts a recording only while its session is still in `Starting`.
When an abandoned session finishes startup late, the controller discards that recording through
the backend off the UI thread. Late events from any other session are ignored.

## Coordinates and monitor identity

Three spaces stay explicit throughout selection and capture.

1. Logical UI points are local to the selector or indicator window.
2. Global physical desktop pixels locate content across the virtual desktop. Monitor origins can
   be negative.
3. Monitor-local physical pixels locate the crop passed to Windows Graphics Capture.

DPI scale applies to local offsets and dimensions. The global monitor origin is added without
scaling. The native `HMONITOR` is carried with the target and passed to capture. Enumeration
order and monitor names are not used as identity. Selections stay within one monitor.

## Capture and encoding pipeline

Windows Graphics Capture captures the monitor. `src/capture.rs` crops each frame before it leaves
the callback. Only the owned crop continues to the pipeline. The operating system source is still
the monitor, so capture exclusion and cropping are separate concerns.

`Pipeline::push` is non-blocking. It ignores identical pending content and coalesces content when
the configured frame interval has not elapsed. The queue has an 8-frame ceiling and a 64 MiB RGBA
byte budget. The queue always allows at least one frame, even if it exceeds that budget. If the
encoder falls behind, the pending timeline retains its start time and the latest content replaces
older content without shortening the GIF.

The timeline rounds absolute timestamps to centiseconds. The first frame starts at zero. The last
pending frame extends to the stop instant. GIF delays are at least 2 centiseconds because shorter
delays are not consistently respected by players. Duplicate frames do not create extra GIF frames
and do not remove their elapsed time.

The encoder runs on `grif-encoder`. It uses the `gif` crate with NeuQuant per frame, quantizer
speed 10, infinite repeat, and `DisposalMethod::Keep`. Encoding waits for the worker only after
capture has stopped.

## Output and cancellation

The pipeline creates a same-directory temporary file named like
`.grif-<process>-<session>.gif.part`. The encoder flushes and syncs it before publication. The
publisher reserves the first free `grif-YYYYMMDD-HHMMSS.gif` name, then renames the completed file
into place. Existing files and directories are skipped, with `-2`, `-3`, and later suffixes.

Cancellation, capture failure, encoder failure, and publication failure remove the temporary file.
Startup removes orphaned `.grif-*.gif.part` files in the configured GIF folder. Existing user
files are never overwritten.

## UI and capture exclusion

The selector is a focused, topmost, borderless normal window so it can receive Esc on Windows.
The recording indicator is a non-activatable Rune overlay. Its window requests
`WDA_EXCLUDEFROMCAPTURE` and places the timer and Stop button above or below the crop when space permits. The
exclusion result is reported as a capability and the final GIF is the acceptance check. Windows
display affinity is not a security boundary, and Windows 10 may draw its yellow capture border if
borderless capture is unavailable.

## Updates and privacy

Update polling is independent of capture. Only installed release copies poll. The default feed is
the Grif GitHub release feed. A custom folder or HTTPS feed can be configured as `update_source`
in `%APPDATA%\Grif\config.json`. The app reads `latest.json` and `latest.json.sig`, verifies the Ed25519 signature, compares strict SemVer,
then verifies the installer's declared size and SHA-256 before running the installer. See
[`configuration.md`](configuration.md) for the operational details.

All recording, cropping, encoding, preview decoding, and output stay local. Network access is limited to update checks and installer downloads. WinHTTP sends the update request with the system proxy and a
`Grif/<version>` user agent. Screen pixels, GIFs, settings, and usage data are not sent.

## Related guides

- [`../FINDINGS.md`](../FINDINGS.md) records the investigation, constraints, and pending native validation.
- [`../CONTRIBUTING.md`](../CONTRIBUTING.md) covers repository contribution rules.
- [`testing.md`](testing.md) lists validation commands and native Windows evidence.
- [`releasing.md`](releasing.md) covers packaging, signed feeds, and the release gate.
