# Changelog

All notable changes to Grif are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project
adheres to [Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.13.0] - 2026-12-26

### Added

- Drag inside the amber outline to move the area before you click Play, also to another monitor. It keeps its
  size in pixels and its masks, and only goes where it fits. **Record last region** uses the new place.

### Changed

- While the outline is amber, clicks and the scroll wheel inside the area no longer reach the app below. They
  do again once the recording starts.

## [0.12.0] - 2026-12-26

### Added

- The selector now covers every monitor. Start an area or click a window on any of them, without moving
  the pointer there before pressing the shortcut.
- While adjusting, drag the area to another monitor or press Tab to send it there. Shift + Tab goes back.
  The area keeps its size in pixels and its masks. If it does not fit on that monitor, it stays where it is
  and Grif tells you. Each recording is still one area on one monitor.
- The pointer shows when a drag will move the area.

## [0.11.0] - 2026-12-26

### Added

- Grif shows a notification when its automatic check finds a new version. Click it to open About,
  where you can install the update. It appears once per version while Grif runs, and waits until you
  finish recording.

## [0.10.0] - 2026-12-26

### Capture the moment you want

Select an area before the scene starts. Grif now waits at **00:00** until you click **Play**
or press your recording shortcut again. You can leave the area ready for as long as you need.
Grif creates no recording file during that wait, and the wait uses none of your time limit.

![Ready, recording and paused controls in Grif](https://raw.githubusercontent.com/CallMeFabioo/grif/aa6ad1ae9c1d5af255e9e4ca62b533150d5e7003/docs/recording-controls.svg)

### Use the recording controls

- **Amber · Ready** — Click **Play** to start. **Cancel** or Esc dismisses the selection.
- **Red · Recording** — Click **Pause** to skip part of a video. The timer stops.
- **Gray · Paused** — Click **Play** to continue in the same GIF. Record three seconds,
  pause for a minute, then record two more seconds and you get about five seconds of GIF.
- **Stop** or the recording shortcut saves your GIF, even while paused. Esc discards it.

### Choose when recording starts

In **Settings → Recording → Recording start**, choose **Manual**, **Immediately**, **3 s**
or **5 s**. This choice also applies to **Record again** and can be saved in a profile.
Replay skips the manual wait so it can keep the latest moments ready to save.

After upgrading, settings and profiles without a recording start mode default to **Manual**.
If you used a countdown, select it again and save any profiles that should use it.

### Timing and reliability

- Grif now uses the time spent waiting for Play to let the selector disappear, avoiding an
  extra 150 ms delay when the area is already ready.
- Pause and Stop become available once Grif has a frame to save. Pausing as soon as the
  controls appear and then stopping no longer leaves you with an empty recording.

## [0.9.0] - 2026-12-25

### Added

- Grif on Apple Silicon checks for updates and lets you install them from About. Releases now
  share a signing identity to preserve Screen Recording access. Install the first update from
  0.8.0 manually and grant access again.

## [0.8.0] - 2026-12-23

### Added

- A first version for macOS 15 on Apple Silicon, as a disk image. It records, replays, edits and shares like
  the Windows app, from the menu bar. It has no Apple signature yet: macOS blocks it the first time, until you
  allow it in System Settings → Privacy & Security. It does not update itself, and a new version needs the Screen
  Recording permission again. Retina displays have not been tried yet.

### Changed

- When the monitor's resolution changes during a recording, Grif stops and saves what it recorded until
  then. Before, it discarded the recording, or went on with another part of the screen.

## [0.7.0] - 2026-12-23

### Changed

- Grif is now written in Blood instead of Rust. Settings, favorites and recent files carry over.
- The installer is about a quarter of its previous size.
- Grif starts faster and uses much less memory while it waits in the tray.
- Windows and buttons change at once, without the short fades. Settings and About open in the middle of
  the screen.
- Open windows and the tray menu follow Windows when it changes between light and dark.

### Fixed

- The tray icon comes back after Windows Explorer restarts.

## [0.6.1] - 2026-12-21

### Changed

- Recordings keep closer to the chosen frame rate when much of the region changes, such as while
  scrolling or playing a video. Grif now encodes frames on up to four processor threads.
- Large recordings finish saving sooner after you stop.
- The preview loads faster when only a small part of the screen changes.

## [0.6.0] - 2026-12-12

### Added

- Select a highlighted window or press E to adjust a region. Lock the aspect ratio, use
  preset sizes, nudge the edges in physical pixels and save favorite regions.
- Draw opaque privacy masks before capture. Favorites and repeated regions keep their masks.
- Choose **Start replay…** or press R in the selector to buffer the last 10, 20 or 30 seconds
  in memory. Save with the shortcut or discard with Esc.

## [0.5.0] - 2026-12-12

### Added

- Open **Edit** in the preview to trim a range, change playback speed, set a play count,
  shorten inactive sections or hold the final frame. Edits always save a new GIF.
- Scrub the timeline or type a time in seconds and export the selected frame as a
  full-resolution PNG.

## [0.4.0] - 2026-12-12

### Added

- Start immediately or count down for three or five seconds. Pause and resume without adding
  the pause to the saved GIF. The recording controls also show the approximate encoded size.
- Highlight the cursor, animate clicks, show scroll direction, display Ctrl+C, Ctrl+V and
  Ctrl+Z, or zoom in on clicks. Each effect is optional and off by default.
- Save up to four named profiles for recording and demo settings.

## [0.3.0] - 2026-12-12

### Added

- Choose 2, 5, 10 MB or a custom size in **Optimize**. Grif saves a new GIF only if it
  meets the limit, preserving the original, duration and repeat setting.

### Changed

- The encoder writes only the changed part of each frame and keeps unchanged pixels
  transparent within that area. Palette refinement helps smooth gradients and text edges.

## [0.2.0] - 2026-12-12

### Added

- Record the same region again from the preview or the tray. Grif checks the display before starting.
- Open the last five GIFs from the tray and clear the list without deleting the files.
- Drag a GIF out of its preview, copy its path, rename it or move it to the Recycle Bin.
- Choose **Preview**, **Copy + preview** or **Copy only** after saving. If automatic copying
  fails, the preview still opens with the saved file.

## [0.1.5] - 2026-12-11

### Added

- Updates from GitHub: installed copies read the project's GitHub releases over HTTPS (WinHTTP,
  system proxy) at start and every six hours, and offer a newer release in the tray and About.
- The update manifest is signed: copies accept `latest.json` only with a valid Ed25519 signature
  (`latest.json.sig`) from the release key, whatever the feed.
- Settings: **Check for updates** switch.
- `update_source` also accepts an `https://` base URL; plain `http://` is refused.
- `package-windows.ps1 -GitHubRelease` signs the manifest and publishes the GitHub release.

### Changed

- A default package follows the GitHub releases instead of having no feed. `-UpdateFeed FOLDER`
  still builds in a folder feed, now with a signed manifest.

## [0.1.4] - 2026-12-11

### Fixed

- Starting a new recording right after abandoning one no longer loses it: when the abandoned
  session's capture finished starting late, it replaced the active capture, and Stop then failed
  with "recording was not active".
- A folder with the name the GIF was about to take no longer loses the recording: the name counts
  as taken and the next one (`-2`, `-3`, …) is used.
- The update manifest refuses an installer name with a colon (such as `C:setup.exe`), which could
  point outside the update feed.

### Changed

- The end-to-end test refuses to run while another Grif is open, names a missing second monitor,
  and is the release gate; `bump-version.ps1` warns when its report does not clear a release.

## [0.1.3] - 2026-12-11

### Added

- Settings: **Change…** picks the GIF folder with the Windows folder dialog.
- Settings: **Start with Windows** switch (the per-user `Run` value the installer also writes).
- The first launch opens Settings, so a new user sees Grif is running and its shortcut.

### Changed

- The installer accepts Windows 10 version 2004 (build 19041) or later, x64. Grif is still
  validated only on Windows 11 x64.
- `grif.exe` links the C runtime statically and needs no Visual C++ Redistributable.
- Packaging builds no update feed into `grif.exe` unless `-UpdateFeed` is given, so a shared
  installer carries no path from the build machine; a copy without a feed does not poll.

### Fixed

- Tray **Open GIF folder** opens the current folder after it changes, without a restart.

## [0.1.2] - 2026-11-30

### Fixed

- About Grif: the license text now aligns with the application card's text column.

## [0.1.1] - 2026-11-29

### Added

- Application icon shared by the tray, the About window, and `grif.exe`, with version details
  embedded in the executable.
- **About Grif** in the tray menu: version, recording shortcut, configuration file, GIF folder,
  update status, and a copyable version summary for bug reports.
- MIT license and third-party notices.
- Per-user Windows installer (Inno Setup), with optional desktop and autostart shortcuts.
- `grif://quit`, used by the installer to close a running copy cleanly before replacing files.
- Automatic update checks for installed release copies, with a `latest.json` feed, strict SemVer,
  SHA-256 verification, silent installation, and a relaunch outcome note.

## [0.1.0] - 2026-11-29

### Added

- Initial MVP: global shortcut, region selection, Windows Graphics Capture recording, GIF
  encoding, animated preview, persistent settings, and a command-line recording mode.
