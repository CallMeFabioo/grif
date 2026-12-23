# Blood migration

Grif is migrating from Rust to [Blood](https://github.com/anomalyco/blood). The branch is
`t3/migrate-to-blood`. The Rust implementation stays in place and keeps shipping until the Blood
app replaces every module.

## Layout

- `package.blood` at the repository root defines the Blood package `grif` with `src: "src"`.
- Blood sources live beside the Rust sources as `src/*.blood` (namespace `grif`).
- `.blood/` is the local Blood store and is ignored by Git.

## Status

| Phase | Scope | State |
| --- | --- | --- |
| 0 | Scaffold and pure session core: `geometry`, `timeline`, `session`, `controller` | Done (25 Blood tests) |
| 0b | Application icon drawing (`icon.blood`) | Done (1 Blood test) |
| 0c | `settings`, `favorites`, `recent`, `output`, `cli`, `frame`, `version`, `update` (feed/manifest/signature), `demo/paint`, `demo/zoom`, `demo/effects`, `gif_writer`, `encoder` (delta), `edit`, `optimize`, `paths` | Done (73 Blood tests) |
| 1 | Runtime logic: `pipeline`, `replay`, `clock`, `neuquant` (same palettes and indices as the Rust encoder), `net` | Done, except parallel encoding: Blood uses one encoder task |
| 2a | Windows base in `native/grif_win.c` and `win`: monitors, DPI, local time, Windows Graphics Capture (`capture`), WinHTTP (`WebGet`), and the `--record-region` command (`cli`, `main`) | Done, verified with live recordings and the signed release feed |
| 2b | File actions (`file_actions`: rename, recycle, copy, drag, open, reveal) and start with Windows (`autostart`) | Done; drag, open and reveal still need a run from the UI |
| 2c | Tray icon, menu and tooltip (`tray`) and global shortcuts (`shortcut`, Esc while recording) | Done |
| 2d | Region selector (`selector`), recording frame and controls (`indicator`), their native windows (`overlay`) and the resident app (`app`) | Done, verified with live sessions on one 1920×1080 monitor at 100% |
| 2e | Demo effects during capture: input observer (`demo/observe`) and painting (`Painter` in `capture`) | Done |
| 3 | UI in `pkg/ui` (native windows, text, controls) replacing Rune | Pending |
| 4 | Packaging, installer, CI and Windows release flow on Blood; then delete Rust | Pending |

## Port notes

- Paths are `str` in Blood (Rust used `PathBuf`); the monitor handle is `i64` (Rust `isize`).
- Blood traits have no associated types: `Backend<R>` carries the recording type as a parameter,
  and `Controller<B, R>` bounds it with `Discard` because the struct stores and drops it.
- The `SessionId` field is `SessionId.value`. Phase/Event/Effect strings are owned `str` copies.
- `Timeline` tracks `pending_frame: Option<F>` and `pending_start: u64` separately so taking the
  pending frame with `std.mem.take` does not borrow the timeline.

- `native/grif_win.c` holds only COM/WinRT and Win32 calls; policy (timing, masks, limits) stays in Blood.
- The tray and the hotkeys share one hidden top-level window on its own thread. Rune uses a message-only
  window, which never gets `TaskbarCreated`, so its icon is lost when Explorer restarts.
- The selector and the indicator are native layered windows drawn from a list of shapes, not `pkg/ui`: on
  Windows its overlay never takes the keyboard and cannot let clicks through only part of itself. Unlike
  the Rune ones, their buttons are not exposed to screen readers. The selector works from the keyboard,
  and the tray menu can stop or discard; Pause has only its button.
- Until the UI is ported, a tray notice replaces the result window (a click shows the file), Settings opens
  `config.json` (reread before each session) and About is a notice with the version.
- Not in the Blood app yet: update check, single instance, `grif://` links.
- With demo effects on, the recording task repaints the latest frame on a timer, since a static desktop
  delivers none. Only the mouse hook has a thread of its own, in C; it keeps nothing from outside the
  recorded area and asks for C, V and Z only while Ctrl is held.
- Build with `--release` to record with the zoom: at 1920×1080 a frame takes about 14 ms, against 56 ms
  in a development build.
- Tasks are scoped, so `record_screen` blocks its own task and `RecordControl` pauses, stops or discards it.

## Try it

```sh
blood build grif.main --release -o grif-blood.exe
./grif-blood.exe                     # the app: tray icon, shortcut, selector
./grif-blood.exe --record-region 0,0,640,400 --seconds 3 --output-dir .
```

The app uses the same settings as the Rust one. Quit that one first, or point `GRIF_CONFIG` to another
`config.json` with a different shortcut.

## Verify

```sh
blood check
blood test
blood lint
```

`blood lint` exits 1 with `unwired_export` warnings until the UI calls the ported modules; any other
warning is a regression. All three run against the Blood package in the repository root. The Rust suite remains
`cargo test --locked`.
