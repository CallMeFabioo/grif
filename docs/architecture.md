# Grif architecture

Grif is a Windows desktop application that selects one region on one monitor, records that
region, and publishes a local GIF. It is written in Blood, with its Windows calls
in one C file. Windows Graphics Capture provides monitor frames. The application does not upload
captures or use a remote recording service.

The implementation is validated on Windows 11 x64. The installer accepts Windows 10 version 2004
or later on x64, but the Windows 10 path still needs runtime validation.

[The migration notes](blood-migration.md) list what changed from the Rust version, up to 0.6.1.

## Runtime map

```text
Shortcut or tray action
  → Controller.dispatch → Session.step_with_countdown → effects → Backend
  → selector → confirmed target, crop-local masks and optional replay interval
  → Play or configured start → Windows capture → cropped and masked RGBA frames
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
| [`src/app.blood`](../src/app.blood) | The resident app: tray, shortcuts, overlays and capture worker around the session |
| [`src/controller.blood`](../src/controller.blood) | UI-independent event/effect orchestration and ownership of the active recording |
| [`src/session.blood`](../src/session.blood) | Explicit session phases, events, effects, and `SessionId` checks |
| [`src/geometry.blood`](../src/geometry.blood) | Coordinate spaces, drag normalization, DPI conversion, clamping, and selection limits |
| [`src/tray.blood`](../src/tray.blood) | Tray icon, its menu, and the global shortcuts, which share one native window |
| [`src/overlay.blood`](../src/overlay.blood) | Drawings for the selector and the recording controls, and the native windows that show them |
| [`src/selector.blood`](../src/selector.blood) | Window hit testing, physical adjustments, masks and confirmation |
| [`src/indicator.blood`](../src/indicator.blood) | Outline, countdown, timer, size estimate and recording controls |
| [`src/ui_task.blood`](../src/ui_task.blood) | The task that owns the ordinary windows, and the tasks that do their slow work |
| [`src/ui_state.blood`](../src/ui_state.blood) | What those windows show and what they ask for |
| [`src/ui_kit.blood`](../src/ui_kit.blood) | Look and controls of those windows, on top of `pkg/ui` |
| [`src/result_view.blood`](../src/result_view.blood) | Saved-file result window: preview, copy, open, and reveal actions |
| [`src/editor_view.blood`](../src/editor_view.blood) | Source-time selection, exact time fields and edit actions |
| [`src/settings_view.blood`](../src/settings_view.blood) | Settings controls |
| [`src/about_view.blood`](../src/about_view.blood) | Version, configuration paths, update state, and copyable build details |
| [`src/preview.blood`](../src/preview.blood) | GIF decoding and playback for the result window |
| [`src/edit.blood`](../src/edit.blood) | GIF composition, timing edits and full-size PNG export |
| [`src/optimize.blood`](../src/optimize.blood) | Bounded size-target attempts from the original file |
| [`src/favorites.blood`](../src/favorites.blood) | Persistent monitor geometry, crop and masks |
| [`src/recent.blood`](../src/recent.blood) | Recent GIF paths and history cleanup |
| [`src/file_actions.blood`](../src/file_actions.blood) | Drag, clipboard, rename and recycling |
| [`src/capture.blood`](../src/capture.blood) | Live recording: crop, masks, timestamps, and stop handling |
| [`pkg/capture`](../pkg/capture/src/frames.blood) | A package of its own: what waiting for a frame promises, on every system |
| [`src/demo.blood`](../src/demo.blood) | Effects from the mouse and keyboard on masked frames, with `src/demo/` |
| [`src/replay.blood`](../src/replay.blood) | Bounded rolling history of self-contained compressed GIF frames |
| [`src/pipeline.blood`](../src/pipeline.blood) | Timeline, backpressure, encoder ownership, finalization, and publication |
| [`src/timeline.blood`](../src/timeline.blood) | Timestamped content to GIF centisecond durations |
| [`src/encoder.blood`](../src/encoder.blood) | Changed rectangles between frames, over `gif_writer` and the `neuquant` palette |
| [`src/output.blood`](../src/output.blood) | Temporary files, unique names, publication, and orphan cleanup |
| [`src/settings.blood`](../src/settings.blood) | JSON settings defaults, validation, and saving |
| [`src/update.blood`](../src/update.blood) | Feed parsing, Ed25519 verification, installer hashing, and update outcome notes |
| [`src/net.blood`](../src/net.blood) | HTTPS-only requests used by the update subsystem |
| [`src/native.blood`](../src/native.blood) | The [ports](#ports): what Grif asks of the operating system |
| [`src/record/main.blood`](../src/record/main.blood) | A recorder without windows, to try the capture alone |
| [`src/version.blood`](../src/version.blood) | Version and build label |

## Ports

`src/native.blood` declares one service for each capability of the operating system. A function names
the ports it uses in `needs`, so its signature shows what it can touch. `main` and the tests provide
all of them as `Native`.

| Port | What it does | macOS |
| --- | --- | --- |
| `DisplaySys` | The list of displays, their geometry, the pointer and the window under it | Yes |
| `CaptureSys` | Frames of one display's crop | Yes |
| `FileSys` | Rename without replacing, open, reveal, recycle, copy and drag | Yes |
| `HostSys` | Local time, environment, log, error texts, single instance, launching a program | Yes, including verified app replacement and relaunch |
| `InputSys` | Presses and wheel turns, for the demo effects | Yes |
| `OverlaySys` | The selector, one window for each display, and the recording controls | Yes |
| `ShellSys` | Tray icon, menu, notices and global shortcuts | Yes, in the menu bar |
| `WindowSys` | Theme, icon, fonts, focus, folder dialog and key recorder for ordinary windows | Yes |
| `HttpSys` | HTTPS for the update check | Yes, via URLSession |
| `AutostartSys` | Starting with the user's session | Yes, from an app bundle |

Every system implements the same C functions, named `grif_*`. A program links only the functions it
reaches.

ScreenCaptureKit takes the crop in points, and Grif keeps pixels: `native/grif_mac.m` divides by the
display's scale. It keeps only the latest frame, stamped with the same clock as Blood's, and leaves
Grif's own windows out of the capture. macOS lists Grif among the applications to leave out only once it
has a window or its menu bar icon.

On macOS the icon, its menu and the shortcuts belong to the main thread, where `ui_task` runs. While no
window is open, `wait_letter` keeps taking system events instead of blocking on the mailbox. A click on the
icon opens the menu; on Windows a left click starts a selection. Grif never gets a Dock icon:
`GrifApplication` refuses the one `pkg/ui` asks for. Two programs may hold the same shortcut there, so a
conflict is reported only when macOS refuses the shortcut.

macOS places displays in points. With different scales their pixels would overlap, so Grif spreads the
origins of all displays by the largest scale; positions inside a display stay plain pixels. The selector
is a panel that takes the keyboard without making Grif the active app. Command counts as Ctrl in it.

`pkg/ui` draws under the title bar of a Mac window. `WindowSys.dress` moves the bar above the content, so
both systems share one layout. `GrifApplication` sees every key first: it feeds the shortcut recorder and
quits on Command+Q. It also answers the system when the user logs out or opens Grif again.

`grif_capture_next` may come back early without a frame, and may forget that the capture ended.
`capture.Frames` waits again until the timeout has passed and keeps the ending, so
`src/capture.blood` sees the same behavior on every system. Its tests run it against a copy of the
Windows wait, in every short order of events. They do not test the C code itself.

## Session lifecycle

The usual path is `Idle → Selecting → Ready → Starting → Recording → Finishing → Done`.
In `Ready`, Play or the shortcut starts capture. The clock and encoder have not started yet.
A drag inside the area sends `TargetMoved`, which stays in `Ready` with the new target. Every other phase ignores it.
Immediate start skips `Ready`, and timed start replaces it with `Countdown`. A `Paused` session can resume, save or cancel.
Cancellation returns the session to `Idle`. A matching `CaptureFailed` during startup or recording,
or `FinishFailed` during finalization, enters `Error` and produces a `ShowError` effect.
The user can dismiss a result or error, or start a new session directly from either state.

1. A registered shortcut or the tray's Record action dispatches `Event.Hotkey`.
2. `Session` allocates a `SessionId` and asks the backend to open the selector. The backend lists
   the displays and places one selector window on each, up to eight. The display under the pointer,
   or the favorite's, is always among them and gets the keyboard. Keys and pointer events from any
   of the windows reach the one `Selector`.
3. The selector converts a drag from global desktop pixels to physical pixels local to the monitor
   where it began. It normalizes all drag directions, clamps to that monitor, rejects areas smaller
   than 8 px on either side, and applies `max_width` and `max_height`. While editing, a drag inside
   the area or Tab can take it to another display. The area always lies on one display and keeps its
   size in pixels and its masks. A display without room for it is refused, never made to fit.
   Esc or the shortcut cancels selection.
4. The selector returns the target, crop-local masks, favorite state and optional replay
   interval together. The shell accepts this result only for the active selecting ID. Repeating
   a region retains its masks. A new session ID prevents implicit replay activation.
5. The 150 ms compositor grace period starts when the selector or previous result closes.
   Time waiting for Play or a countdown counts toward that delay. A worker
   rechecks the native monitor handle, origin, dimensions, scale, bounds and masks. One worker
   owns the capture until it has stopped. A replacement waits for that worker to leave.
6. For a regular GIF, the worker announces recording once the first frame is pending.
   This makes Pause followed immediately by Stop safe even on a static desktop.
   The indicator requests capture exclusion and lets clicks through outside its controls.
   A temporary Esc shortcut can discard the session. The duration limit uses the
   QPC clock and does not wait for a frame. It excludes pauses and rejects
   queued frames composed before a resume. Replay has no automatic save timer.
7. The callback reads only the cropped GPU buffer. It removes row padding, sets alpha and
   fills masks with opaque black before sharing owned pixels. With effects enabled, a timer
   renders a copy of the latest masked crop even on a still screen. Masks are applied again
   after zoom. Pausing drops the input observer and pending animations.
8. Stop freezes active time. The worker stops capture and finalizes the last frame up to that
   instant. A discarded recording stops the same way and removes its file. A change of the
   monitor's resolution also stops the recording and saves what came before it.
9. A successful finish records the path and optionally copies the file on the worker. A
   successful copy-only session returns to idle. A failed automatic copy opens the result with
   an error and keeps the saved GIF. Preview and export workers stop when their result closes.

`Controller.capture_ready` accepts a recording only while its session is still in `Starting`.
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

A selector window reports the pointer in pixels of its own display, also while a drag is over
another one. `App` adds the origin of that display and gives the selector a global desktop pixel. The
selector finds the display under it and keeps the area in pixels local to its display. The distance
between the pointer and the corner of an area being moved stays in physical pixels, whatever the
scales. `Grip.carry` in `src/geometry.blood` is the one rule for this move, also for a drag in `Ready`. On macOS, where points do not carry over between displays of different scales,
`native/grif_mac.m` computes a pixel outside the window from the pointer's global place.

## Capture and encoding pipeline

Windows Graphics Capture captures the monitor. The native layer crops each frame before it leaves
the callback. Only the owned crop continues to the pipeline. The operating system source is still
the monitor, so capture exclusion and cropping are separate concerns.

`Pipeline.push` is non-blocking. It ignores identical pending content and coalesces content when
the configured frame interval has not elapsed. The queue has an 8-frame ceiling and a 64 MiB RGBA
byte budget. Frames held by the encoder threads count against them, apart from the one frame a
single thread would hold anyway. Capture rejects a single raw crop larger than that budget. If the
encoder falls behind, the pending timeline retains its start time and the latest content replaces
older content without shortening the GIF.

The timeline rounds absolute timestamps to centiseconds. The first frame starts at zero. The last
pending frame extends to the stop instant. GIF delays are at least 2 centiseconds because shorter
delays are not consistently respected by players. Duplicate frames do not create extra GIF frames
and do not remove their elapsed time.

The encoder runs on up to four tasks: half the logical processors, and
no more than the queue holds. Each task takes the next frame and keeps its source pixels as the
reference for the one after it. It then quantizes and LZW-compresses its patch without a lock, and
waits for its turn to write. A patch depends only on two source frames, so the file is the same,
byte for byte, with any number of tasks. Besides its queued frame, each task can hold the
previous source frame, a copy of the changed rectangle with the quantizer's working data, and
its compressed patch. An error is reported for the first frame, in order, that failed.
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

The selector and the recording controls are native layered windows drawn from a list of shapes. The
selector has one window for each display. They are topmost and take the focus, so Esc works after a click on
any of them. Only the display with the area shows the toolbar, and a window is redrawn only when its drawing changed. The controls never take the focus.

The outline lets every click through, except in `Ready`: there it takes the pointer, but never the focus, so
that a drag inside it moves the area. The pressed window holds the mouse and stays open in its place until the
drag ends. Meanwhile one click-through guide window on each display shows where the area is, in the slots of
the closed selector, and the bar is hidden. A drop opens the outline and the bar at the new place. Anything
that leaves `Ready` closes the guides and drops the drag.

The window of the controls requests
`WDA_EXCLUDEFROMCAPTURE` and places the timer and Stop button above or below the crop when space permits. The
exclusion result is reported as a capability and the final GIF is the acceptance check. Windows
display affinity is not a security boundary, and Windows 10 may draw its yellow capture border if
borderless capture is unavailable.

## Updates and privacy

Update polling is independent of capture. Only installed release copies poll. The default feed is
the Grif GitHub release feed. A custom folder or HTTPS feed can be configured as `update_source`
in `%APPDATA%\Grif\config.json`. The app reads `latest.json` and `latest.json.sig`, verifies the Ed25519 signature, compares strict SemVer,
then verifies the installer's declared size and SHA-256 before running the installer.
`src/update_notice.blood` decides when a new release is announced; the app shows the notice only while no
session is active. See
[`configuration.md`](configuration.md) for the operational details.

All recording, cropping, encoding, preview decoding, and output stay local. Network access is limited to update checks and installer downloads. WinHTTP or URLSession sends the update request with the system proxy and a
`Grif/<version>` user agent. Screen pixels, GIFs, settings, and usage data are not sent.

## Related guides

- [`../FINDINGS.md`](../FINDINGS.md) records the investigation, constraints, and pending native validation.
- [`../CONTRIBUTING.md`](../CONTRIBUTING.md) covers repository contribution rules.
- [`testing.md`](testing.md) lists validation commands and native Windows evidence.
- [`releasing.md`](releasing.md) covers packaging, signed feeds, and the release gate.
