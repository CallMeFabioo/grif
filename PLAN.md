# Implementation plan — Grif

Each step is a small commit that builds and passes the tests (`cargo fmt --check`, `cargo check`, `cargo test`).
Based on `AGENTS.md` and `FINDINGS.md`.

## Adopted defaults (may change later)

| Topic | Default |
| --- | --- |
| Shortcut | `ctrl+alt+g` (starts selection; stops while recording) |
| FPS | 15 |
| Limits | 60 s duration, maximum region 1920×1200 physical pixels, queue of 8 frames / 64 MiB |
| Output folder | `%USERPROFILE%\Videos\Grif` |
| Name | `grif-YYYYMMDD-HHMMSS.gif`, with `-2`, `-3`… suffix if it already exists |
| Start | immediately after releasing the mouse and hiding the selector (no countdown) |
| Cursor | included by default |
| Configuration | `%APPDATA%\Grif\config.json` |

## Steps

All completed and committed (see `git log`). Each has tests; the final proof is step 13.

1. ✅ **Skeleton** — `git init`, `Cargo.toml` with Rune pinned to revision `29aacb6…`, toolchain 1.99.1, minimal window.
2. ✅ **Geometry** — typed coordinate spaces (logical, physical desktop, physical monitor), drag normalization, bounds clipping, empty-area rejection. Tests.
3. ✅ **Session state machine** — `Phase` enum (idle, selecting, starting, recording, finishing, done, error), `step(event) -> effects`, session identity. Transition and late-event tests.
4. ✅ **Timeline** — timestamps → centisecond durations without accumulated error, pending frame, duration until stop. Tests.
5. ✅ **Output** — unique names, temporary file, publication without overwriting, cleanup. File failure tests.
6. ✅ **GIF encoder** — worker with bounded queue (frames and bytes), quantization, temporary-file writing. Test decodes the generated GIF and checks size, colors, and duration.
7. ✅ **Windows capture** — `windows-capture` by `HMONITOR`, cropping before leaving the callback, owned timestamped frames, external stop independent of new frames. `--record-region` CLI mode for testing without the UI.
8. ✅ **Selector** — focused, borderless, topmost Rune window covering the monitor; drag, mask, dimensions, Esc. Headless tests.
9. ✅ **Recording indicator** — non-activatable overlay excluded from capture, with elapsed time and Stop button.
10. ✅ **Controller + shortcut + tray** — integrates everything: global shortcut, tray menu, one session at a time.
11. ✅ **Result** — window with Open, Open folder, Copy file.
12. ✅ **Persistent settings** — JSON; shortcut, FPS, cursor, folder.
13. ✅ **End-to-end proof** — harness opens a fixture window with a known pattern, sends shortcut and drag via `SendInput`, stops recording, and verifies the GIF (dimensions, colors, duration, absence of controls).

## Outside the MVP / next steps

- Selector on all monitors simultaneously (currently opens on the cursor's monitor).
- ✅ Choose the output folder through the UI (Settings → GIF folder → **Change…**).
- Global palette/dithering and changed-region optimization for smaller GIFs.
- Code signing and an HTTPS update feed.

## Distribution and updates

Planned with Runeshot as a reference. The feed starts as a local folder; the source is isolated so
an HTTPS feed can replace it later.

14. ✅ **App identity** — code-drawn icon with a committed multi-size `assets/grif.ico`, icon and
    version details in `grif.exe`, **About Grif** window, MIT license, third-party notices, and
    changelog.
15. ✅ **Windows installer** — Inno Setup per user, Start Menu/desktop/autostart options, clean
    stop and relaunch through `grif://quit`.
16. ✅ **Update feed** — `latest.json`, strict SemVer, SHA-256, tray/About offer, silent install,
    and an outcome note for the relaunched build.
17. ✅ **Release tooling** — `scripts/bump-version.ps1` (Cargo.toml, Cargo.lock, changelog, commit
    and tag) and `scripts/package-windows.ps1` (build, installer, feed, checksums). Signing is
    deferred and documented.
