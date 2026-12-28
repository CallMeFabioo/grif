<p align="center">
  <img src="https://raw.githubusercontent.com/CallMeFabioo/grif/main/docs/grif.png" width="76" height="76" alt="">
</p>
<h1 align="center">Grif</h1>
<p align="center"><strong>Record part of your screen as a GIF on Windows, with a first version for macOS.</strong></p>
<p align="center">
  <a href="https://github.com/CallMeFabioo/grif/releases/latest"><strong>Download for Windows (.exe)</strong></a> ·
  <a href="https://grif.fabiodecarvalho.dev">Website</a> ·
  <a href="https://github.com/CallMeFabioo/grif/blob/main/CHANGELOG.md">What's new</a> ·
  <a href="https://github.com/CallMeFabioo/grif/issues/new">Report a bug</a>
</p>
<p align="center">
  <a href="https://github.com/CallMeFabioo/grif/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/CallMeFabioo/grif"></a>
  <a href="https://github.com/CallMeFabioo/grif/actions/workflows/ci.yml"><img alt="Windows CI" src="https://github.com/CallMeFabioo/grif/actions/workflows/ci.yml/badge.svg?branch=main"></a>
  <img alt="Windows x64" src="https://img.shields.io/badge/Windows-x64-0078D4">
  <a href="https://github.com/CallMeFabioo/grif/blob/main/LICENSE"><img alt="License" src="https://img.shields.io/github/license/CallMeFabioo/grif"></a>
</p>

Show a teammate how to reproduce a bug or walk someone through a few clicks. Grif waits in the
system tray, saves the GIF on your computer and opens a preview so you can share it right away.

![Illustrated walkthrough of selecting a checklist, recording two clicks, stopping and copying the GIF](https://raw.githubusercontent.com/CallMeFabioo/grif/main/docs/walkthrough.gif)

## Getting started

1. Download `Grif-<version>-windows-x64-setup.exe` from the [latest release](https://github.com/CallMeFabioo/grif/releases/latest). Run it to install Grif for your Windows account. No administrator rights are required.
2. Open Grif. **Settings** appears the first time. Close it.
3. Press <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>G</kbd> and drag around the area, on any monitor. The amber outline marks the area ready to record. Drag inside it to move the area, also to another monitor.
4. Click **Play** or press the shortcut to start. Use **Pause** and **Play** to skip parts.
5. Click **Stop** or press the shortcut to save, even while paused.

The preview plays your GIF and shows its dimensions, duration and file size. Choose **Copy file**
to paste it into another app, drag the preview to attach the GIF or choose **File actions → Show in folder** to find it in Explorer.

### On a Mac

There is a first version for macOS 15 on Macs with Apple Silicon. It has been tried only on displays at scale 1, not on Retina.

1. Download `Grif-<version>-macos-arm64.dmg` from the [latest release](https://github.com/CallMeFabioo/grif/releases/latest), open it and drag Grif to Applications.
2. Open Grif. macOS blocks it, because it has no Apple signature yet. Check that the download comes from the official releases, then choose **System Settings → Privacy & Security → Open Anyway**.
3. Press <kbd>Control</kbd> + <kbd>Option</kbd> + <kbd>G</kbd>. The first time, macOS asks for the Screen Recording permission. Allow it and open Grif again.

Grif waits in the menu bar. If you use 0.8.0, install the first update manually and grant Screen
Recording again. If macOS still shows the old permission, remove Grif from the list and add the
new copy in Applications. Subsequent releases use the same signing identity to preserve access.

## Features

- **Select a window or region.** Click a highlighted window or drag a rectangle. Press **E**
  before dragging to adjust the area, cover private details with opaque masks or save a favorite.
- **Record at your pace.** Set a countdown, pause and resume, or use **Record again** for the
  same area and masks. Grif keeps its controls out of the GIF. A static screen keeps its duration.
- **Show your steps.** In **Demo**, turn on a cursor halo, click rings, scroll arrows, shortcut
  badges or zoom. Save up to four combinations of recording and demo settings in **Profiles**.
- **Save what just happened.** Choose **Start replay…** from the tray and select an area.
  Press **R** in the selector to cycle through 10, 20 or 30 seconds and off. Once armed, the
  indicator stays visible. Click **Save** or press the recording shortcut to save the recent
  interval. Esc discards it. Grif only buffers the area while replay is active.
- **Edit the timing.** Drag the trim handles or type exact times. Change speed, set a play
  count, shorten idle time or freeze the last frame. Use **Play** on the image to preview
  the edit before saving. Pause to export the displayed frame as a PNG.
- **Fit a file limit.** **Optimize** tries to fit the GIF into 2, 5, 10 or a custom number of
  MB. Both editing and optimization save new files and leave the original intact.
- **Find and share recordings.** Reopen the last five GIFs from the tray. Copy a file or path,
  rename it or send it to the Recycle Bin. Automatic copying can also skip the preview.

## Keyboard shortcuts

| When | Default shortcut | Action |
| --- | --- | --- |
| Grif is in the tray | <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>G</kbd> | Select an area |
| Selecting | E, then drag or click | Adjust before recording |
| Selecting | Shift + drag | Keep a 16∶9 aspect ratio |
| Selecting | 1 / 2 / 3 | Choose 640 × 360, 800 × 600 or 1280 × 720 |
| Selecting | R | Change the replay length or switch replay off |
| Adjusting | Drag inside the area | Move it, also to another monitor |
| Adjusting | Tab / Shift + Tab | Send the area to the next / previous monitor |
| Adjusting | Arrows / Shift + arrows | Move / resize by one physical pixel |
| Adjusting | M, then drag / Ctrl + Z | Cover an area / undo the last mask |
| Adjusting | F / H / Enter | Toggle favorite / move the controls / confirm |
| Ready (amber outline) | Drag inside the area | Move it, also to another monitor. Clicks and the scroll wheel inside it do not reach the app below until you start recording |
| Ready | <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>G</kbd> | Start recording |
| Recording, paused or replaying | <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>G</kbd> | Stop and save |
| Selecting, ready, counting down, recording or paused | <kbd>Esc</kbd> | Cancel and discard |

## Settings

Open **Settings…** from the Grif tray icon. If you don't see it, expand the hidden icons on the taskbar.

| Setting | Default |
| --- | --- |
| Shortcut | Ctrl + Alt + G |
| Frames per second | 15 |
| Show cursor | On |
| Maximum duration | 60 seconds of active recording |
| Recording start | Manual (Play) |
| Demo effects | Off |
| After saving | Preview |
| GIF folder | `%USERPROFILE%\Videos\Grif` |
| Start with Windows | Off unless selected during setup |
| Check for updates | On |

The default selection limit is **1920 × 1200 physical pixels**. See [Configuration](https://github.com/CallMeFabioo/grif/blob/main/docs/configuration.md) for advanced settings and command-line recording.

## Privacy & updates

Recording works offline. Grif keeps your files, recent paths and favorite regions on your
computer and sends no telemetry. A mask covers a fixed area inside the selection. Check its
position before recording if a window has moved. Shortcut badges recognize only Ctrl+C, Ctrl+V
and Ctrl+Z while the pointer is inside the active region.

The installed app checks GitHub for updates five seconds after launch and every six hours after that.
GitHub sees your IP address and the Grif version in the request. When a new version is out, Grif shows
a notification once, never during a recording. Click it, or open **About Grif…** from the tray or menu bar,
to review the update. Grif verifies the signed manifest before offering an update. When you choose **Install**,
it downloads the package and checks its size and SHA-256. On macOS it also verifies the app's
signing identity and version, replaces the app in place and reopens it. Grif needs write access
to its enclosing folder. If you cannot update there, install the DMG manually.

## FAQ

<details><summary>Where are my GIFs saved?</summary>

Choose **Open GIF folder** from the tray. To save future recordings somewhere else, go to **Settings… → Files & system → GIF folder → Change…**.
Uninstalling Grif leaves your GIFs and settings in place.
</details>

<details><summary>How do I change the shortcut if another app uses it?</summary>

Open **Settings…**, click **Shortcut** and press a new key combination. You can also start a selection from **Record region** in the tray.
</details>

<details><summary>Can I record across multiple monitors?</summary>

Each recording stays on one monitor. The selector covers every monitor, so you can choose an area on any of them.
To send an area to another monitor, drag it there while its outline is amber. You can also press **E** before
selecting it, then drag it or press <kbd>Tab</kbd>.
Its size in pixels never changes, so it only moves to a monitor where it fits.
</details>

<details><summary>Does Grif record audio?</summary>

No. GIFs contain images and timing information only.
</details>

<details><summary>Does Grif upload my recordings?</summary>

No. You choose where to share a GIF. If you save to a synced folder, your sync service may upload it.
</details>

<details><summary>Why does Windows SmartScreen show a warning?</summary>

The installer has no Authenticode signature yet. Grif signs the update manifest separately.
For a first install, check that the download comes from the [official releases](https://github.com/CallMeFabioo/grif/releases).
</details>

<details><summary>Why doesn't my pasted GIF animate?</summary>

**Copy file** puts the GIF file on the clipboard. Some apps show only the first frame. Try attaching the file from Explorer instead.
</details>

<details><summary>How do I disable update checks?</summary>

Turn off **Check for updates** in **Settings… → Files & system**. You can still use **About Grif… → Check now** or run a newer installer manually.
</details>

<details><summary>Does Grif work on Windows 10?</summary>

Grif has been tested on **Windows 11 x64**. Setup accepts Windows 10 version 2004 (build 19041) or later on x64, but Windows 10 remains untested.
</details>

## Development

Grif is written in [Blood](https://github.com/anomalyco/blood), with its Windows calls in one C file. Blood has
no Windows download yet: [Contributing](https://github.com/CallMeFabioo/grif/blob/main/CONTRIBUTING.md) explains
how to install it.

```powershell
git clone https://github.com/CallMeFabioo/grif.git
cd grif
blood pkg fetch
blood test
blood build grif.main --release -o grif-blood.exe
.\grif-blood.exe
```

Quit any running copy first so the shortcut is available. Builds run from a checkout skip update checks.

## Documentation

| I want to… | Start here |
| --- | --- |
| Set up a checkout or submit a change | [Contributing](https://github.com/CallMeFabioo/grif/blob/main/CONTRIBUTING.md) |
| Trace a recording from shortcut to GIF | [Architecture](https://github.com/CallMeFabioo/grif/blob/main/docs/architecture.md) |
| Choose and run the right tests | [Testing](https://github.com/CallMeFabioo/grif/blob/main/docs/testing.md) |
| Configure Grif or record from the command line | [Configuration](https://github.com/CallMeFabioo/grif/blob/main/docs/configuration.md) |
| Package, sign and publish a version | [Releasing](https://github.com/CallMeFabioo/grif/blob/main/docs/releasing.md) |
| Understand past technical decisions | [Findings](https://github.com/CallMeFabioo/grif/blob/main/FINDINGS.md) |
| See what shipped and what's open | [Roadmap](https://github.com/CallMeFabioo/grif/blob/main/PLAN.md) |
| Work as a coding agent | Read [AGENTS.md](https://github.com/CallMeFabioo/grif/blob/main/AGENTS.md) before editing |

## License

[MIT](LICENSE) · [Third-party notices](THIRD-PARTY-NOTICES.md)
