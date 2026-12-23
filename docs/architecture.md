# Grif architecture

Grif is a Windows desktop application that selects one region on one monitor, records that
region, and publishes a local GIF. Rune owns the desktop shell and UI. Windows Graphics Capture
provides monitor frames. The `gif` crate writes the result. The application does not upload
captures or use a remote recording service.

The implementation is validated on Windows 11 x64. The installer accepts Windows 10 version 2004
or later on x64, but the Windows 10 path still needs runtime validation.

This guide describes the Rust sources. The Blood port keeps the same design and mostly the same module
names. [The migration notes](blood-migration.md) list its sources and what differs.

## Runtime map

```text
Shortcut or tray action
  → Controller::dispatch → Session::step_with_countdown → effects → Backend
  → selector → confirmed target, crop-local masks and optional replay interval
  → optional countdown → Windows capture → cropped and masked RGBA frames
  → optional demo effects → bounded GIF encoder or in-memory replay
  → temporary file → published GIF → optional copy and preview
  → optional edit, PNG or size-limited export to a separate file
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
| [`src/ui/selector.rs`](../src/ui/selector.rs) | Window hit testing, physical adjustments, masks and confirmation |
| [`src/ui/indicator.rs`](../src/ui/indicator.rs) | Capture-excluded outline, countdown, timer, size estimate and interactive recording controls |
| [`src/ui/result.rs`](../src/ui/result.rs) | Saved-file result window, animated preview facts, copy, open, and reveal actions |
| [`src/ui/editor.rs`](../src/ui/editor.rs) | Source-time selection, exact time fields and edit actions |
| [`src/edit.rs`](../src/edit.rs) | Streaming GIF composition, timing edits and full-size PNG export |
| [`src/optimize.rs`](../src/optimize.rs) | Bounded size-target attempts from the original file |
| [`src/favorites.rs`](../src/favorites.rs) | Persistent monitor geometry, crop and masks |
| [`src/recent.rs`](../src/recent.rs) | Recent GIF paths and history cleanup |
| [`src/file_actions.rs`](../src/file_actions.rs) | OLE drag and clipboard, rename and recycling |
| [`src/ui/preview.rs`](../src/ui/preview.rs) | GIF decoding and playback for the result window |
| [`src/ui/settings_ui.rs`](../src/ui/settings_ui.rs) | Settings controls and immediate persistence |
| [`src/ui/about.rs`](../src/ui/about.rs) | Version, configuration paths, update state, and copyable build details |
| [`src/capture.rs`](../src/capture.rs) | Windows Graphics Capture, monitor identity, crop extraction, timestamps, and stop handling |
| [`src/demo.rs`](../src/demo.rs) | Session-scoped input observation and effects on masked frames |
| [`src/replay.rs`](../src/replay.rs) | Bounded rolling history of self-contained compressed GIF frames |
| [`src/pipeline.rs`](../src/pipeline.rs) | Timeline, backpressure, encoder ownership, finalization, and publication |
| [`src/timeline.rs`](../src/timeline.rs) | Timestamped content to GIF centisecond durations |
| [`src/encoder.rs`](../src/encoder.rs) | GIF worker threads, NeuQuant conversion, ordered writing, and encoding statistics |
| [`src/output.rs`](../src/output.rs) | Temporary files, unique names, atomic publication, and orphan cleanup |
| [`src/settings.rs`](../src/settings.rs) | JSON settings defaults, validation, and atomic save |
| [`src/update.rs`](../src/update.rs) | Feed parsing, Ed25519 verification, installer hashing, and update outcome notes |
| [`src/net.rs`](../src/net.rs) | HTTPS-only WinHTTP requests used by the update subsystem |
| [`src/platform.rs`](../src/platform.rs) | DPI awareness, shell actions, monitor input, and per-user autostart |
| [`src/version.rs`](../src/version.rs) | Package or development label and pinned Rune revision shown in diagnostics |

## Session lifecycle

The usual path is `Idle → Selecting → Starting → Recording → Finishing → Done`.
An optional `Countdown` precedes startup. A `Paused` session can resume, save or cancel.
Cancellation returns the session to `Idle`. A matching `CaptureFailed` during startup or recording,
or `FinishFailed` during finalization, enters `Error` and produces a `ShowError` effect.
The user can dismiss a result or error, or start a new session directly from either state.

1. A registered Rune shortcut or the tray's Record action dispatches `Event::Hotkey`.
2. `Session` allocates a `SessionId` and asks the backend to open the selector. The backend reads
   the cursor position, resolves its `HMONITOR`, and places a full-monitor selector window there.
3. The selector converts a drag from logical UI points to physical pixels local to that monitor.
   It normalizes all drag directions, clamps to the monitor, rejects areas smaller than 8 px on
   either side, and applies `max_width` and `max_height`. Esc or the shortcut cancels selection.
4. The selector returns the target, crop-local masks, favorite state and optional replay
   interval together. The shell accepts this result only for the active selecting ID. Repeating
   a region retains its masks. A new session ID prevents implicit replay activation.
5. The selector closes before a countdown or a 150 ms compositor grace period. A worker
   rechecks the native monitor handle, origin, dimensions, scale, bounds and masks. One worker
   owns the capture until it has stopped. A replacement waits for that worker to leave.
6. The indicator requests capture exclusion and lets clicks through outside its controls.
   A temporary Esc shortcut can discard the session. The duration waiter uses a condition
   variable and QPC time, independently of frame delivery. It excludes pauses and rejects
   queued frames composed before a resume. Replay has no automatic save timer.
7. The callback reads only the cropped GPU buffer. It removes row padding, sets alpha and
   fills masks with opaque black before sharing owned pixels. With effects enabled, a timer
   renders a copy of the latest masked crop even on a still screen. Masks are applied again
   after zoom. Pausing drops the input observer and pending animations.
8. Stop freezes active time. The worker stops capture and finalizes the last frame up to that
   instant. Disconnecting the command channel discards the worker's recording.
9. A successful finish records the path and optionally copies the file on the worker. A
   successful copy-only session returns to idle. A failed automatic copy opens the result with
   an error and keeps the saved GIF. Preview and export workers stop when their result closes.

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
byte budget. Frames held by the encoder threads count against them, apart from the one frame a
single thread would hold anyway. Capture rejects a single raw crop larger than that budget. If the
encoder falls behind, the pending timeline retains its start time and the latest content replaces
older content without shortening the GIF.

The timeline rounds absolute timestamps to centiseconds. The first frame starts at zero. The last
pending frame extends to the stop instant. GIF delays are at least 2 centiseconds because shorter
delays are not consistently respected by players. Duplicate frames do not create extra GIF frames
and do not remove their elapsed time.

The encoder runs on up to four threads named `grif-encoder`: half the logical processors, and
no more than the queue holds. Each thread takes the next frame and keeps its source pixels as the
reference for the one after it. It then quantizes and LZW-compresses its patch without a lock, and
waits for its turn to write. A patch depends only on two source frames, so the file is the same,
byte for byte, with any number of threads. Besides its queued frame, each thread can hold the
previous source frame, a copy of the changed rectangle with the quantizer's working data, and
its compressed patch. An error or a panic is reported for the first frame, in order, that failed.
The queue is then dropped, at the latest when the next frame arrives.

The encoder writes a full opaque first frame and compares each subsequent crop with the source
pixels of the one before it. The smallest changed rectangle uses transparent indices for
unchanged pixels and Keep disposal. A transparency collision falls back to a full opaque image.
A repeated queued image can carry its delay in a transparent 1 × 1 frame. At 256 colors the
encoder refines each palette entry using the mean of its assigned pixels. The indicator reads a
relaxed atomic byte counter, updated after each written frame.

Replay keeps an independent LZW-compressed history of up to 64 MiB, alongside its bounded
RGBA queue, pending crop and working buffers. The worker trims on active time even during
a static interval. Under pressure it merges short spans into later samples. Save clips the
interval to the requested window and writes the surviving frames with rounded boundaries.
Cancellation drops the in-memory buffer without opening an output file.

## Output and cancellation

The pipeline creates a same-directory temporary file named like
`.grif-<process>-<session>.gif.part`. The encoder flushes and syncs it before publication. The
publisher renames the completed file to the first free `grif-YYYYMMDD-HHMMSS.gif` name using
an atomic same-directory move that refuses to overwrite another entry. Existing files and directories are skipped, with `-2`, `-3`, and later suffixes.

Cancellation, capture failure, encoder failure, and publication failure remove the temporary file.
Startup removes orphaned `.grif-*.gif.part` files in the configured GIF folder. Existing user
files are never overwritten.

The preview caches at most 48 MiB of reduced frames and preserves their combined delays.
While loading, it re-averages only the preview pixels whose source area changed since the last
cached frame, including changes made by frame disposal. Scrubbing a coalesced preview decodes
the precise source composition on the worker. The editor uses source centiseconds and writes a
new GIF or PNG. Optimization tries up to eight profiles with an output byte limit, then checks
the file size before publication. Closing the preview cancels pending work and prevents a late
response from updating the next result.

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
