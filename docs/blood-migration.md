# Blood migration

Grif has been ported from Rust to [Blood](https://github.com/anomalyco/blood) on the branch
`t3/migrate-to-blood`. The Blood app does everything the Rust one does. The Rust sources are still
in the repository, and the published 0.6.1 was built from them.

## Layout

- `package.blood` at the repository root defines the Blood package `grif` with `src: "src"`.
- Blood sources live beside the Rust sources as `src/*.blood` (namespace `grif`).
- `native/grif_win.c` holds only COM, WinRT and Win32 calls. Policy, layout and drawing are in Blood.
- `.blood/` is the local Blood store and is ignored by Git.

| Area | Blood sources |
| --- | --- |
| App, tray, shortcuts, single instance, `grif://` links | `app`, `tray`, `shortcut`, `main` |
| Session rules, geometry, timing | `session`, `controller`, `geometry`, `timeline`, `clock` |
| Capture, demo effects, replay | `capture`, `demo/*`, `replay` |
| GIF encoding and decoding | `pipeline`, `encoder`, `neuquant`, `gif_writer`, `gif_reader` |
| Selector and recording controls | `selector`, `indicator`, `overlay` |
| Result, Settings and About windows | `ui_task`, `ui_state`, `ui_kit`, `*_view`, `preview` |
| Editing, optimizing, files | `edit`, `optimize`, `file_actions`, `output`, `recent`, `favorites` |
| Updates and releases | `update`, `update_task`, `net`, `release`, `build_info` |

## What is left

- **Deleting the Rust sources.** This waits for the maintainer's decision. It also means replacing the
  Rust end-to-end test, the Tear models and the snapshot example, which have no Blood version yet.
- **Continuous integration.** The workflow checks only the Rust sources. Blood has no Windows download
  (checked up to v0.0.20), so a runner cannot install a pinned version. Run the checks below locally.
- **Not tried yet with the Blood app:** a second monitor, scales other than 100%, a real Explorer restart, Windows 10, and Narrator or NVDA
  themselves (the names, states and actions were read through UI Automation).

## Differences from the Rust app

- Text is drawn by Windows instead of Rune, so its edges look slightly thinner. The font is Inter in both.
- Windows and buttons change at once. The Rust app fades and slides some of them.
- Settings and About open in the middle of the screen, and the rename field is focused.
- The failure window has a title of its own, "Grif — Attention".
- The tray icon comes back when Explorer restarts. Rune's hidden window never hears about that.
- An editor hint shows over its control. In the Rust app the Idle time hint also shows over the label.
- Open windows and the tray menu follow Windows when it changes between light and dark.
- `--record-region` also takes `--replay SECONDS`.
- The installer is about 3 MB instead of 12 MB.

## Port notes

- `pkg/ui` only loads fonts from files, so the app writes its embedded Inter faces to `%TEMP%\Grif`.
  `scripts/make-fonts.py` cuts them from the variable font.
- Preparing the capture device and the result window takes about half a second, so both are made ready
  while the user is selecting or recording, and released afterwards.
- With Blood 0.0.19, a build on an old compiler database once produced a smaller `grif.exe` whose windows
  never opened, without any error. Give builds that matter a new database (`--db DIR`).
- Paths are `str` in Blood (Rust used `PathBuf`); the monitor handle is `i64` (Rust `isize`).
- Blood traits have no associated types: `Backend<R>` carries the recording type as a parameter,
  and `Controller<B, R>` bounds it with `Discard` because the struct stores and drops it.
- The selector and the indicator are native layered windows drawn from a list of shapes, not `pkg/ui`: on
  Windows its overlay never takes the keyboard and cannot let clicks through only part of itself. They
  describe their buttons to screen readers themselves (`OverlayAccess` in `native/grif_win.c`).
- `pkg/ui` ignores `WM_MOUSELEAVE`, so `leave_proc` in `native/grif_win.c` reports the pointer leaving.
- GIF frames are encoded on up to four tasks. The file is the same, byte for byte, with any number.
- With demo effects on, the recording task repaints the latest frame on a timer, since a static desktop
  delivers none. Only the mouse hook has a thread of its own, in C; it keeps nothing from outside the
  recorded area and asks for C, V and Z only while Ctrl is held.
- `libvcruntime` is linked in, so `grif.exe` needs no Visual C++ runtime.
- Tests must not write to the real `Run` registry key. A test program that did was quarantined by
  Microsoft Defender, so the test now uses a key of its own. An unsigned build that turns on **Start with
  Windows** may be flagged for the same reason.

## Try it

[Contributing](../CONTRIBUTING.md#the-blood-version) explains how to install Blood.

```powershell
blood build grif.main --release -o grif-blood.exe
.\grif-blood.exe                     # the app: tray icon, shortcut, selector
.\grif-blood.exe --record-region 0,0,640,400 --seconds 3 --output-dir .
```

Use `--release`: at 1920×1080 a frame with zoom takes about 14 ms, against 56 ms in a development build.
The app uses the same settings as the Rust one. Quit that one first, or point `GRIF_CONFIG` to another
`config.json` with a different shortcut.

## Verify

```powershell
blood check
blood test
blood lint
```

`blood lint` exits 1 because of `unwired_export` advice. Any other warning is a regression. The Rust
suite remains `cargo test --locked`.

## Package

`scripts/package-windows.ps1` builds the installer from the Blood sources; [Releasing](releasing.md) has
the whole procedure. The release tool replaces the Rust examples `release_sign` and `update_check`:

```powershell
blood build grif.release.main -o release-tool.exe
.\release-tool.exe public                 # the key the app trusts; also keygen, sign and verify
.\release-tool.exe check dist\github      # what a feed offers; GitHub without a folder
.\release-tool.exe icon assets\grif.ico   # after changing the drawing in src/icon.blood
```
