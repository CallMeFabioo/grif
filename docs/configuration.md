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
| `shortcut` | string | `ctrl+alt+g` | Rune shortcut syntax. An empty value loads as the default. A conflicting replacement keeps the previous registration. |
| `fps` | integer | `15` | `1..=50` in JSON. The Settings window offers `10`, `15`, `20`, and `30`. |
| `cursor` | boolean | `true` | Include the cursor in captured monitor frames when true. |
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
The encoder queue holds at most eight frames. Its 64 MiB budget allows at least one frame even when that frame alone exceeds the budget.

## Recording controls

- The default global shortcut is **Ctrl+Alt+G**. It opens the selector, then stops and saves while
  recording.
- The selector opens on the monitor under the cursor. Drag in any direction. Esc cancels the
  selection.
- Recording starts when the mouse is released and the selector has closed. There is no countdown
  or confirmation step.
- The indicator's **Stop** button and the recording shortcut finalize the GIF. Esc while recording
  discards the session without publishing a GIF.
- Reaching `max_duration_secs` finalizes normally and publishes what was captured.
- A static screen remains visible until the stop instant. The GIF preserves elapsed time even when frames are dropped or combined.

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

The result window provides **Open**, **Show in folder**, and **Copy file**. Copy file puts the GIF
file on the Windows clipboard as a file-list item. It does not place a static image or decoded GIF
frames on the clipboard. Whether another application pastes that file as an animated GIF depends
on the destination application.

## Start with Windows

The Settings switch writes the per-user registry value
`HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Grif` with the quoted path of the running
`grif.exe`. This setting is not stored in `config.json` and does not require administrator rights.
The installer uses the same value and removes it during uninstall.

## Command-line mode

Passing `--record-region` selects a diagnostic capture path instead of starting the tray UI. The
region uses global physical desktop pixels and must fit inside one monitor.

This example immediately records three seconds of the primary display. Use a test window
with no personal content in the selected area. Run it from a checkout after `cargo build --locked`.

```powershell
.\target\debug\grif.exe --record-region "100,100,480,320" --seconds 3 --fps 15 --output-dir ".\proof\cli"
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

Automatic checks run only in an installed release copy. A plain `cargo run` or `cargo build`
copy is marked as development and does not poll. A packaged executable without the sibling Inno
Setup uninstaller is also treated as non-installed.

When enabled, the installed app checks five seconds after startup. A folder feed is checked every
minute. A web feed is checked every six hours. The About window's **Check now** action runs a check
regardless of the automatic switch.

Grif uses `update_source` first, then a folder embedded by `-UpdateFeed`, then the GitHub URL below. An invalid explicit source disables the feed.

```text
https://github.com/CallMeFabioo/grif/releases/latest/download/
```

Each feed must contain these three files.

```text
latest.json
latest.json.sig
Grif-<version>-windows-x64-setup.exe
```

`latest.json` must be signed by Grif's Ed25519 release key. To trigger an offer, its `version` must be valid SemVer and
strictly newer than the running version. Its `installer` must be a plain `.exe` file name in the
feed. `size` must be positive and `sha256` must be 64 hexadecimal characters. The optional `notes`
value is shown in About. The manifest is capped at 64 KiB and the signature at 1 KiB before
verification.

When you choose **Install**, Grif copies the installer to `%TEMP%\Grif-update`, checks the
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
`scripts/package-windows.ps1 -UpdateFeed FOLDER`. See [`releasing.md`](releasing.md).

Web update checks and installer downloads use Windows WinHTTP, the system proxy,
HTTPS, 30-second timeouts, response-size caps, and the user agent `Grif/<version>`. GitHub sees the
request's normal network metadata such as the IP address. Grif sends no recordings, settings, or
usage data.

## Related guides

- [`architecture.md`](architecture.md) explains the session, capture, and encoding pipeline.
- [`../CONTRIBUTING.md`](../CONTRIBUTING.md) covers repository contribution rules.
- [`testing.md`](testing.md) lists unit, headless, model-based, and native Windows checks.
- [`releasing.md`](releasing.md) covers versioning, packaging, signed manifests, and publication.
