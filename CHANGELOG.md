# Changelog

All notable changes to Grif are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project
adheres to [Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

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
