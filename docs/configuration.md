# Grif configuration

Grif stores settings locally in JSON. The tray's **Settings…** window applies each change and
saves it immediately. The first launch creates the file with defaults and opens Settings.

## Settings file

The normal path is `%APPDATA%\Grif\config.json`. `GRIF_CONFIG` can point a development or test
run at another file. The file uses the current English property names only. There are no legacy
keys or command-line aliases.

```json
{
  "shortcut": "ctrl+alt+g",
  "fps": 15,
  "cursor": true,
  "recording_start": "manual",
  "after_save": "preview",
  "demo": {
    "cursor_highlight": false,
    "clicks": false,
    "scroll": false,
    "shortcuts": false,
    "zoom": false
  },
  "profiles": [],
  "output_dir": "C:\\Users\\you\\Videos\\Grif",
  "max_duration_secs": 60,
  "max_width": 1920,
  "max_height": 1200,
  "check_for_updates": true,
  "update_source": null
}
```

| Key | Type | Default | Accepted or normalized values |
| --- | --- | --- | --- |
| `shortcut` | string | `ctrl+alt+g` | Modifiers and one key, joined with `+`. An empty value loads as the default. A conflicting replacement keeps the previous registration. |
| `fps` | integer | `15` | `1..=50` in JSON. The Settings window offers `10`, `15`, `20`, and `30`. |
| `cursor` | boolean | `true` | Include the cursor in captured monitor frames when true. |
| `recording_start` | string | `manual` | Wait for Play (`manual`), start `immediately`, or count down for 3 or 5 seconds (`after_three`, `after_five`). |
| `after_save` | string | `preview` | `preview`, `copy_and_preview` or `copy_only`. Automatic copy applies to new recordings only. |
| `demo` | object | all off | Enable the pointer halo, click rings, scroll arrows, shortcut badges and zoom independently. |
| `profiles` | array | `[]` | Up to four named sets of `fps`, `cursor`, `max_duration_secs`, `recording_start` and `demo`. |
| `output_dir` | string path | `%USERPROFILE%\Videos\Grif` | Empty paths load as the default. The folder is created when a recording starts. |
| `max_duration_secs` | integer | `60` | `1..=600` in JSON. The Settings window offers `30`, `60`, `120`, and `300`. |
| `max_width` | integer | `1920` | `16..=7680` physical pixels. This is a per-session selection limit. |
| `max_height` | integer | `1200` | `16..=4320` physical pixels. This is a per-session selection limit. |
| `check_for_updates` | boolean | `true` | Enables automatic feed polling for an installed copy. **Check now** in About remains available when this is false. |
| `update_source` | string path, HTTPS URL, or `null` | `null` | A folder, UNC share, or `https://` base URL. Empty values use the packaged/default feed. Other URL schemes are refused. |

Missing properties use defaults. A property outside its accepted range is replaced with its
default. Invalid JSON leaves the original file untouched, runs with defaults, and reports the
configuration error. Saves write a temporary JSON file and rename it into place.

`max_width` and `max_height` are physical pixel limits. The selection must also be at least 8 px
wide and 8 px high, fit within one monitor, and stay on the monitor identified at selection time.
The encoder queue holds at most eight frames within 64 MiB. A single RGBA crop must fit
within that budget. A profile name can contain up to 24 characters. Saving under the same
name updates it. Applying a profile leaves the folder, clipboard, shortcut and update policy alone.

## Recording controls

The default shortcut **Ctrl+Alt+G** opens the selector on every monitor.
Drag in any direction or click the highlighted part of a window, on any of them. The selected rectangle stays
fixed on that display even if the window moves. Hold Shift while dragging for 16∶9, or press
**1**, **2** or **3** for a centered 640 × 360, 800 × 600 or 1280 × 720 region.

Press **E** before releasing the mouse to adjust the selection first. Drag inside it or move
it with the arrows. Shift + arrows resize it. Each key moves one physical pixel. A drag can also
take the selection to another monitor, and **Tab** sends it to the next one. It keeps its size in
pixels, so it only goes where it fits. **M** toggles
mask drawing. Drag inside to cover sensitive pixels, and press Ctrl+Z to undo the latest of up
to 32 masks. **F** toggles a favorite. **H** moves the toolbar. Press Enter to confirm.

Grif keeps the last four favorites in `config.favorites.json` beside the settings file. It records
the monitor geometry, crop and masks. Select a favorite from the tray to review it before
recording. A change of display geometry or invalid mask prevents reuse. Unstar and confirm
to remove a favorite. **Record last region** reuses the last confirmed area and masks in this
process. Verify that the content is still aligned with the masks before repeating.

![Grif controls in Ready, Recording and Paused states](recording-controls.svg)

By default, the amber **Ready** outline stays at 00:00 until you click **Play** or press the
shortcut. **Cancel** or Esc closes it without creating a file. **Recording start** also applies
to **Record last region**. Replay skips the manual wait.

While the outline is amber, drag inside it to move the area, also to another monitor. It keeps its size in
pixels and its masks, stops at the edge of its monitor until the pointer crosses to another one, and only
goes where it fits. The app below gets no clicks and no scroll wheel inside the area until recording starts; a click there
does nothing. Outside the area, and during a countdown or a recording, clicks work as usual.
**Record last region** uses the place where you dropped the area. A favorite keeps the place it had
when you confirmed the selection.

A red outline means recording. **Pause** turns the outline gray and stops the clock.
**Play** continues the same GIF. Static intervals still count
while recording. **Stop**, the shortcut or the time limit saves the GIF. The control panel
estimates size from encoded bytes, so a pending frame or a busy encoder can delay the estimate.
Esc cancels selection, waiting, countdown or recording, including during a pause. The tray also
offers **Discard recording** if Esc is unavailable.

The **Demo** tab enables visual effects on the saved pixels. Mouse events are limited to
the selected area. Shortcut badges sample only Ctrl+C, Ctrl+V and Ctrl+Z (Command on macOS) while the
pointer lies inside both the selection and the foreground window. Very brief chords can be missed. The
observer shuts down while paused. No text or input history is saved separately.

### Replay

Choose **Start replay…** from the tray for a ten-second buffer, or press **R** in the selector
to cycle through 10, 20, 30 seconds and off. Once the area is confirmed, the visible Replay
indicator counts up to the selected duration. **Save** or the shortcut ends the session and
saves at most that much active time. Esc discards it. The normal automatic duration limit
does not end a replay. Each new recording starts with replay off. The compressed history
uses up to 64 MiB in addition to the capture queue and working buffers. Grif may reduce
the number of frames on busy screens.

## Output files and clipboard behavior

The default folder is `%USERPROFILE%\Videos\Grif`. Names use local time with these patterns.

```text
grif-YYYYMMDD-HHMMSS.gif
grif-YYYYMMDD-HHMMSS-2.gif
```

Grif writes `.grif-<process>-<session>.gif.part` beside the destination and publishes only after
the GIF is complete. Existing files and directories are never overwritten. Cancelled or failed
recordings remove the temporary file. Orphaned temporary files from an interrupted run are
removed at startup.

**Copy file** puts a file-list item on the Windows clipboard. The destination decides whether
to animate it. **Copy only** skips the preview after a successful automatic copy. If copying
fails, the saved file still opens in the preview. Drag the preview to another app to copy
the file. **File actions** can copy the path, show the GIF in Explorer, rename it or send it
to the Recycle Bin after confirmation.

The tray stores up to five paths in `config.recent.json` alongside the configuration file.
Clearing recent files removes those entries and leaves the recordings in place.

### Edit and optimize

**Edit** uses source time in seconds with up to two decimals. The start is inclusive and
the end exclusive. Grif trims first, then limits idle frames to 1 or 0.5 seconds, or uses
**Shorten** to reduce holds over 0.5 seconds to 0.1 seconds. It then applies the selected
speed and adds the final freeze. A custom loop count includes the first play. **PNG**
exports the image at the source playhead at its original resolution.

**Optimize** uses decimal MB and accepts 0.001 through 4096 MB. If the source fits, the copy
is byte-for-byte identical. For larger sources, Grif tries lower frame rates, smaller dimensions
and fewer colors while retaining duration and looping. If none of the profiles fit, no copy is
published. Optimization accepts up to 4 GiB, 8,847,360 canvas pixels and 30,001 frames.
Output names end in `-edited.gif`, `-frame.png` or `-optimized.gif` with a number
added when needed.

## Start with Windows

The Settings switch writes the per-user registry value
`HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Grif` with the quoted path of the running
`grif.exe`. This setting is not stored in `config.json` and does not require administrator rights.
The installer uses the same value and removes it during uninstall.

## Command-line mode

Passing `--record-region` selects a diagnostic capture path instead of starting the tray UI. The
region uses global physical desktop pixels and must fit inside one monitor.

This example immediately records three seconds of the primary display. Use a test window
with no personal content in the selected area. Run it from a checkout after `blood build grif.main --release -o grif-blood.exe`.

```powershell
.\grif-blood.exe --record-region "100,100,480,320" --seconds 3 --fps 15 --output-dir ".\proof\cli"
```

Pass `X,Y,WIDTH,HEIGHT` as one argument. Add `--no-cursor` to hide the pointer.

Defaults are 3 seconds, the default GIF folder, 15 FPS, and cursor capture enabled. `X` and `Y`
may be negative on a monitor left of or above the primary display. Width and height must be
positive. A successful run exits with code 0 and prints one JSON object containing `file`,
`frames_received`, `gif_frames`, `duration_cs`, and `coalesced`. An invalid region or capture
failure prints an error to stderr and exits with code 1. CLI mode does not open the tray or result
window and does not apply the Settings window's duration or selection-size limits.

When starting a new instance, Grif also accepts `--settings` and `--about` to open the corresponding window
after startup. These switches do not change the saved configuration.

## Update feed

Automatic checks run only in an installed release copy. A copy built with a plain
`blood build` is marked as development and does not poll. Windows looks for the Inno Setup uninstaller beside the executable.
macOS requires a release app bundle outside the mounted disk image and App Translocation.

When enabled, the installed app checks five seconds after startup. A folder feed is checked every
minute. A web feed is checked every six hours. The About window's **Check now** action runs a check
regardless of the automatic switch.

When an automatic check finds a new version, Grif shows a system notification with its number and `notes`.
A click opens About, where **Install** is. Each version is announced once while Grif runs; after a restart
it may be announced again. During a session, from the selection to the saved GIF, the notification waits
for the end. It is dropped if the feed stops offering the version meanwhile. **Check now** answers in About
and shows no notification.

Grif uses `update_source` first, then a folder embedded by `--feed`, then the GitHub URL below. An invalid explicit source disables the feed.

```text
https://github.com/CallMeFabioo/grif/releases/latest/download/
```

A cross-platform feed contains these four files. A Windows-only folder feed can omit the disk image.

```text
latest.json
latest.json.sig
Grif-<version>-windows-x64-setup.exe
Grif-<version>-macos-arm64.dmg
```

`latest.json` must be signed by Grif's Ed25519 release key. To trigger an offer, its `version` must be valid SemVer and
strictly newer than the running version. Its `installer` must be a plain `.exe` file name in the
feed. `size` must be positive and `sha256` must be 64 hexadecimal characters. The optional `notes`
value is shown in About and, cut to 200 bytes, in the notification. The manifest is capped at 64 KiB and the signature at 1 KiB before
verification.

macOS reads `installer`, `size` and `sha256` from the signed `macos_arm64` object in the same
manifest. The DMG name must match the version exactly. Grif mounts it read-only, copies Grif.app
to a temporary directory on the installation volume and checks the bundle version and code
signature against the running app's designated requirement. It swaps the two bundles atomically.
If Launch Services rejects the launch, Grif attempts to restore the previous bundle.

On Windows, when you choose **Install**, Grif copies the installer to `%TEMP%\Grif-update`, checks the
declared size and SHA-256, writes an installer log, and runs the setup silently. The installer asks
the running copy to close, replaces the installed files, and starts the new copy. The new copy
reads a short-lived `update-pending` note and reports success or failure in About. A failed update
leaves the current copy running.

To switch feeds, quit Grif and merge one of these examples into `config.json` before restarting.

```json
{
  "check_for_updates": true,
  "update_source": "C:\\Users\\you\\Grif-updates"
}
```

```json
{
  "check_for_updates": true,
  "update_source": "https://updates.example.test/grif/"
}
```

The custom feed still needs the same signed manifest and installer contract. HTTP, FTP, and other
URL schemes are rejected. Maintainers can publish a folder feed with
`release-tool.exe package --feed FOLDER`. See [`releasing.md`](releasing.md).

Web update checks and installer downloads use WinHTTP on Windows and URLSession on macOS,
HTTPS, timeouts, response-size caps, and the user agent `Grif/<version>`. GitHub sees the
request's normal network metadata such as the IP address. Grif sends no recordings, settings, or
usage data.

## Related guides

- [`architecture.md`](architecture.md) explains the session, capture, and encoding pipeline.
- [`../CONTRIBUTING.md`](../CONTRIBUTING.md) covers repository contribution rules.
- [`testing.md`](testing.md) lists unit, headless, model-based, and native Windows checks.
- [`releasing.md`](releasing.md) covers versioning, packaging, signed manifests, and publication.
