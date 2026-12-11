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
- **Configure locally:** change the shortcut, FPS, cursor capture, duration limit, GIF folder, and
  Start with Windows from the tray's **Settings…**. The first launch opens Settings on its own.
- **Preserve timing:** static pauses remain in the GIF, including the time before you stop.
- **Identify the build:** **About Grif…** in the tray shows the version, shortcut, configuration
  file, and GIF folder, with a copyable summary for bug reports.

Grif runs on **Windows 11 x64**, where it has been validated. The installer also accepts
**Windows 10 version 2004 (build 19041) or later, x64**, the first release with the capture APIs
Grif uses, but Grif has not been tested on Windows 10 yet. Capture is limited to one region on one
monitor per session.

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

## Install

1. Download `Grif-<version>-windows-x64-setup.exe` from the
   [latest release](https://github.com/CallMeFabioo/grif/releases/latest).
2. Run it. Grif is not code-signed, so Windows SmartScreen may stop it the first time: choose
   **More info > Run anyway**.
3. Setup installs Grif for your user only, without administrator rights, in
   `%LOCALAPPDATA%\Programs\Grif`, and adds a Start menu shortcut. A desktop shortcut and
   **Start Grif with Windows** are optional.

Grif needs Windows 11 x64, where it has been validated, or Windows 10 version 2004 or later x64,
which the installer accepts but which has not been tested yet. It needs no Visual C++
Redistributable.

On first launch Grif opens its Settings window, so you can see that it is running (the tray icon
may be hidden in the taskbar's overflow) and which shortcut records. See [Usage](#usage).

**Updates.** The installed copy checks the GitHub releases and offers each new version from the
tray (see [Updates](#updates)). Running a newer setup by hand also works: it upgrades the existing
installation and keeps your settings and GIFs.

**Uninstall.** Windows **Settings > Apps > Installed apps > Grif > Uninstall**. This removes the
program and the Start with Windows entry. Your settings (`%APPDATA%\Grif`) and GIFs
(`%USERPROFILE%\Videos\Grif`) stay; delete those folders to remove them too.

## Build from source

Install [Rust through rustup](https://rustup.rs/) and the Visual Studio Build Tools
with **Desktop development with C++** and a Windows SDK. The repository pins its
Rust toolchain in `rust-toolchain.toml`; Cargo downloads the pinned Rune dependencies.

```powershell
git clone https://github.com/CallMeFabioo/grif.git
cd grif
cargo run --release
```

After building, you can also launch `target\release\grif.exe` directly. A copy built from source
never updates itself; only the installed copy does. `grif.exe` links the C runtime statically
(`.cargo/config.toml`), so it runs on a clean machine too. To build the installer, see
[Releasing](#releasing).

## Usage

Start Grif from the Start menu (or with `cargo run --release` in a checkout).

1. The app stays in the system tray (Grif icon). Default shortcut: **Ctrl+Alt+G**.
2. Press the shortcut with the cursor on the desired monitor: the screen dims slightly while live content remains visible.
3. Drag to select the area (Esc cancels). Recording starts when you release.
4. While recording, the red area outline and **■ Stop** button remain on screen but outside the GIF;
   mouse clicks still work inside the area. Stop with the same shortcut or the button;
   **Esc** discards the recording without creating a GIF.
5. The result window plays a GIF preview and shows dimensions, duration, and size, with
   **Copy file**, **Open**, and **Show in folder** actions.

GIFs are saved to `%USERPROFILE%\Videos\Grif` as `grif-YYYYMMDD-HHMMSS.gif`
without overwriting. Settings (shortcut, FPS, cursor, maximum duration, GIF folder) are available
from the tray menu → **Settings…** and saved in `%APPDATA%\Grif\config.json`; **Change…** next to
the GIF folder opens the Windows folder picker, and the tray's **Open GIF folder** follows the change
without a restart. **Start with Windows** in Settings writes the per-user
`HKCU\Software\Microsoft\Windows\CurrentVersion\Run` value `Grif` (the same one the installer's
task writes) with the running `grif.exe`'s path; it is not stored in `config.json`.

Configuration keys are `shortcut`, `fps`, `cursor`, `output_dir`, `max_duration_secs`,
`max_width`, `max_height`, `check_for_updates`, and `update_source`. Only the current Grif names
and paths are supported; there are no legacy configuration fallbacks or command-line aliases.

Recording without the interface, useful for diagnostics:

```powershell
grif --record-region X,Y,WIDTH,HEIGHT --seconds 3 [--output-dir FOLDER] [--fps 15] [--no-cursor]
```

## Updates

An installed release copy reads the [GitHub releases](https://github.com/CallMeFabioo/grif/releases)
five seconds after starting and then every six hours. When the newest release is a strictly newer
version, the tray gains **Update to `<version>`…** and **About Grif…** shows the version, the
release notes, and an **Install** button. Installing downloads the setup, verifies its size and
SHA-256, runs it silently, and Grif closes and reopens on the new version. A failed install leaves
the current copy running and opens About with the installer log path.

**What is checked.** Grif reads `latest.json` and `latest.json.sig` from
`https://github.com/CallMeFabioo/grif/releases/latest/download/` over HTTPS only (WinHTTP, with the
system proxy). The manifest is read only when its Ed25519 signature matches the release key built
into the app, and it names the installer's size and SHA-256, so a changed download is refused too.
Manifest and signature are capped at 64 KiB and 1 KiB; the installer at the size the manifest
gives.

**What is sent.** Nothing but the HTTPS requests themselves: GitHub sees your IP address and the
User-Agent `Grif/<version>`. No recordings, settings, or usage data leave the computer. Turn
**Check for updates** off in Settings to stop the automatic checks; **Check now** in About still
works.

**Another feed.** `update_source` in `config.json` replaces GitHub with a folder (local, a share,
or a synced folder) or another `https://` base URL; it must publish the same three files, signed
with the same key. `scripts/package-windows.ps1 -UpdateFeed FOLDER` publishes to a folder:

```json
{
  "check_for_updates": true,
  "update_source": "C:\\Users\\you\\Grif-updates"
}
```

Development builds (`cargo build`) and copies without the Inno uninstaller (`unins000.exe`) never
check for updates. To read a feed by hand, with the same signature check:
`cargo run --example update_check [-- FOLDER_OR_URL]`.

## Releasing

For maintainers. Building the installer requires [Inno Setup 6](https://jrsoftware.org/isinfo.php)
(`winget install JRSoftware.InnoSetup`), and publishing requires the GitHub CLI (`gh`). A release
is tagged and packaged only after the end-to-end test passes against the release build (see
[Which test a change needs](#which-test-a-change-needs)):

```powershell
.\scripts\bump-version.ps1 patch -Commit        # set the candidate version before testing
cargo build --release; cargo build --examples
target\debug\examples\e2e.exe --release        # release gate: must end with "0 failure(s)"
git push origin main                            # wait for Windows CI to pass
git tag -a vX.Y.Z -m "Release vX.Y.Z"          # use the tested version
git push origin vX.Y.Z
.\scripts\package-windows.ps1 -GitHubRelease -Notes "One line on what changed"
```

The script builds the release, verifies the version embedded in `grif.exe`, runs Inno Setup, and
writes `dist\Grif-<version>-windows-x64-setup.exe` with `SHA256SUMS.txt`. With `-GitHubRelease`
it also signs `latest.json` and publishes the GitHub release of the tag (`gh release create`):
the setup, `latest.json`, `latest.json.sig`, and the version's CHANGELOG section as notes.
Without it nothing is published.

For local review after testing and before tagging, stage the installer, signed manifest
and notes in `dist\github` and verify the local feed. Keep the signing key off CI.

```powershell
.\scripts\package-windows.ps1 -GitHubRelease -NoPublish -Notes "One line on what changed"
cargo run --example update_check -- dist\github
```

The default installer is safe to give to someone else: it contains no path from the build
machine and follows the GitHub releases. The release build also remaps the local source paths
that panic messages carry (your profile, Cargo and rustup folders, the checkout), and the package
fails if `grif.exe` still contains your profile or checkout path. `-UpdateFeed FOLDER` builds a
folder feed into the executable instead and publishes the setup there; use it only for copies
that can reach that folder.

**The signing key.** Installed copies accept a `latest.json` only with a valid Ed25519 signature
(`latest.json.sig`) from the release key, whose public half is built into `src/update.rs`. The
secret lives outside the repository, in `%APPDATA%\Grif-release\update-signing.key` (or the file
`GRIF_SIGNING_KEY` names), and was created once with `cargo run --example release_sign -- keygen`.
**Back it up**: without it no installed copy can be updated again (a new key needs a release
that installed copies would refuse). Never commit it. `cargo run --example release_sign -- public`
prints the public half of the key in use, to compare with `src/update.rs`.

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
| `ui/*` | Selector, indicator (overlay excluded from capture), result with animated preview, settings, and About |
| `ui/kit` | [Hex](https://github.com/anomalyco/hex)-style components using `rune-kit` and the OpenCode theme |
| `icon` | App icon drawn in code; multi-size `.ico` for the executable and installer |
| `version` | Build version, packaged/development label, and Rune revision |
| `update` | Update feed (GitHub releases, a folder, or a URL), signed manifest (Ed25519), strict SemVer, SHA-256, silent install, and outcome note |
| `net` | HTTPS downloads through WinHTTP, with timeouts and a byte cap |
| `controller` | Session controller: runs events through `session` and executes the effects through a `Backend`, discarding late captures from earlier sessions |
| `app` | `Shell`, the controller's `Backend` (selector, indicator, result window, captures), plus shortcut, tray, and update checks |

## Tests

```powershell
cargo fmt --check
cargo check
cargo clippy --all-targets -- -D warnings
cargo test
```

Unit and headless (Rune) tests cover states, coordinates, timeline, queue, files,
encoder (by decoding the generated GIF), and window interactions.

[Windows CI](.github/workflows/ci.yml) runs on pushes and pull requests, and can be started
manually. It checks formatting, all targets and Clippy, runs the tests and both Tear models,
and builds the release executable. Native capture and input tests run locally on Windows.

Visual review using Rune's real renderer (settings, About, result, error; also supports `--theme light`):

```powershell
$env:GRIF_SNAP="about"; cargo run --example snap -- --snap proof/ui/about.png
```

The tray and About icons are drawn in `src/icon.rs`; the same drawing generates the committed
`assets/grif.ico`, which `build.rs` embeds in the executable with the version details. After
changing the drawing, regenerate the `.ico` and rerun the tests:

```powershell
$env:GRIF_WRITE_ICO="1"; cargo test icon
```

### Model-based tests (tear)

Two hosts serve real Grif code to [tear](https://github.com/anomalyco/tear). tear tries actions in
thousands of orders, checks the invariants after every step, and shrinks any failure to the
shortest sequence, with a `tpbt1_` token to replay it (`--replay <token>`).

```powershell
# tear CLI 0.3.1: release asset tear-0.3.1-x86_64-pc-windows-msvc.tar.gz
cargo build --example tear_controller --example tear_pipeline
tear test --host target/debug/examples/tear_controller.exe --runs 2000
tear test --host target/debug/examples/tear_pipeline.exe --runs 2000
```

**Session controller.** [`examples/tear_controller.rs`](examples/tear_controller.rs) drives the
real `Controller` with a fake backend whose captures, finalizations, and duration limits stay
pending until the test delivers them. Invariants: no capture dropped on the UI thread or left
running; indicator, selector, and result window consistent with the phase.

**File path.** [`examples/tear_pipeline.rs`](examples/tear_pipeline.rs) drives the real `Pipeline`
(timeline, bounded queue, encoder, temporary file, publishing) with synthetic frames into a real
temporary folder. The actions are: start a recording (FPS and queue budget vary), frames arriving
(new or repeated content, from 0 ms apart to long static stretches), the encoder taking one frame,
Stop, cancel, an exclusive lock on the `.part` file (real write failures), deleting the folder,
and the user already having a file or folder with the GIF's name. The encoder's progress is the
only thing made explicit: through `encoder::Gate`, a test hook that production pipelines don't
have, the encoder takes frames only when the test says so, so a full queue is chosen rather than
raced. Invariants, checked by decoding each GIF:

- the GIF lasts until the Stop instant (to the centisecond), every frame lasts at least 2 cs, and
  the stats match the file;
- it ends on the last content pushed and shows contents in the order they arrived;
- it is published only when nothing failed, under the first free `grif-<date>[-n].gif` name;
- nothing in the folder is overwritten or lost, and no `.part` or empty reservation is left after
  Stop, cancel, or a failure;
- `push` never blocks, and no more frames are queued than the byte budget and frame limit allow.

**Property-based tests.** `cargo test` also runs [tear-pbt](https://github.com/anomalyco/tear)
properties where a rule must hold over a whole input range, not just at the examples the unit
tests pin:

- `geometry`: any monitor (negative origins, 16 px to 8K, scale 100%–200%) and any drag, a little
  past the window on every side: the same rectangle in every drag direction, inside the monitor,
  each edge within half a pixel of the drag, the global origin added unscaled; a rectangle drawn
  in logical points (`to_logical`) and dragged again selects the same pixels.
- `ui::selector` reuses a headless selector across two sessions. Releasing an old drag must
  leave the next session free to select the correct physical crop with its new monitor and DPI.
- `ui::indicator` checks that the frame contains the crop, that the controls stay inside their
  window and display, and that Stop avoids the crop when space permits above or below it.
- `update::Release::parse`: an accepted installer is always a plain `.exe` file directly in the
  feed folder (names built from every character with a meaning in a Windows path); an accepted
  hash is always 64 lowercase hex digits. The signature tests also check that changing a byte
  of the signed manifest or signature prevents verification.

A failure prints a replay token; tear-pbt keeps failures in `.tear-failures/` (not tracked) and
replays them first. `PBT_SEED`, `PBT_MAX_RUNS` and `PBT_REPLAY` control a run.

### End-to-end test on real Windows

```powershell
cargo build; cargo build --examples
target\debug\examples\e2e.exe            # or: cargo build --release; ...\e2e.exe --release
```

**This moves the mouse and presses keys for ~1 minute: do not use the computer while it runs.**
It opens a fixture window with known colors, drives the app with `SendInput` (shortcut, drag,
Esc, Stop click, settings), and decodes each GIF to check dimensions, colors, duration, and
absence of unexpected pixels. The report is written to `proof/e2e/REPORT.md` (not tracked by Git).
The exit code is 0 when every check passed, 1 when any failed, and 2 when the test refused to run.

Before running it:

- **Quit any other Grif**, including the installed one in the tray (tray → **Quit**). Grif is
  single-instance, so the copy under test would exit at once; the test checks for this and exits
  with code 2 before sending any input.
- **One monitor is enough for the main suite.** The test reads the primary display's bounds
  and DPI. Section 3 puts Stop inside a near-full-height selection, clicks it and checks the
  GIF for unexpected pixels. The isolated test configuration allows up to 4320 px in height.
  Section 3 repeats on each other display. If none is connected the report records a skip.
  A connected display that fails the test still fails the run.
- To exercise only the primary display without disconnecting others, append `--primary-only`.
  This diagnostic run writes to `proof/e2e-primary/` and leaves the release report untouched.

### Which test a change needs

The e2e is the **release gate**: it covers what no in-process test reaches, namely the global
shortcut, focus and Esc in the selector, dragging with real input, dimensions and DPI,
GIF colors and duration against real time, stopping on a static screen, the indicator
kept out of the capture while letting clicks through, `.part` cleanup, unique names, and the
Settings window. The tear tests cover what the e2e, with its one fixed script, only samples: the
order of events in the session controller, and the file path's combinations of frame timing, full
queues, Stop, cancel, write failures, and names already taken.

| Change | Required |
| --- | --- |
| Session flow only: `session.rs`, `controller.rs`, without changing the `Backend` trait | `cargo test` and the `tear_controller` run |
| Capture or the path to the GIF file: `capture.rs`, `pipeline.rs`, `timeline.rs`, `encoder.rs`, `output.rs` | `cargo test`, the `tear_pipeline` run (except for `capture.rs` alone), and the e2e |
| Windows and input: `ui/*`, `platform.rs`, the shortcut, the tray, or the `Shell` in `app.rs` (the controller's `Backend`) | `cargo test` and the e2e; the `tear_controller` run too if the `Backend` trait changed |
| Rune revision, `windows-capture`, or another dependency of those layers | `cargo test`, both tear runs, and the e2e |
| Any release, before it is tagged, packaged, or published | All of the above, with the e2e run against the release build (`--release`) |

A release requires passing CI and `Result: 0 failure(s).` in `proof/e2e/REPORT.md` from the
release build. For changes to monitor selection, DPI, overlay placement or native capture,
also require a successful secondary display run. A skipped display gives no evidence for that
case. Changes to documentation, packaging scripts, or
in-process tests alone need neither the e2e nor the tear runs.

## Known limitations

- One region within a single monitor per session; the selector opens on the cursor's monitor.
- Tested on Windows 11 x64 with two 1920×1080 monitors at 100%. Other scales, and Windows 10
  2004+ (which the installer accepts), need manual testing. On Windows 10 builds without
  `IsBorderRequired`, Windows draws its yellow capture border around the monitor while recording;
  Grif falls back to that instead of failing.
- Indicator exclusion depends on `WDA_EXCLUDEFROMCAPTURE` (Windows 10 2004+), which is not a
  security boundary.
- "Copy file" copies the file; pasting it as an animated GIF depends on the destination app.
- The installer and `grif.exe` are not code-signed, so SmartScreen may ask for confirmation on the
  first install. The update manifest is signed (Ed25519), which guards what installed copies
  accept, but it is not a substitute for Authenticode.

## License

Grif is distributed under the MIT License (see [LICENSE](LICENSE)). Third-party components are
listed in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

