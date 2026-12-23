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
| 1 | Remaining runtime logic: worker-thread encoder queue, `pipeline`, `replay`, `net` | In progress |
| 2 | Windows platform via FFI: capture (Windows Graphics Capture), DPI, tray, hotkeys, selector/indicator windows, clipboard/OLE, file actions, WinHTTP | Pending |
| 3 | UI in `pkg/ui` (native windows, text, controls) replacing Rune | Pending |
| 4 | Packaging, installer, CI and Windows release flow on Blood; then delete Rust | Pending |

## Port notes

- Paths are `str` in Blood (Rust used `PathBuf`); the monitor handle is `i64` (Rust `isize`).
- Blood traits have no associated types: `Backend<R>` carries the recording type as a parameter,
  and `Controller<B, R>` bounds it with `Discard` because the struct stores and drops it.
- The `SessionId` field is `SessionId.value`. Phase/Event/Effect strings are owned `str` copies.
- `Timeline` tracks `pending_frame: Option<F>` and `pending_start: u64` separately so taking the
  pending frame with `std.mem.take` does not borrow the timeline.

## Verify

```sh
blood check
blood test
blood lint
```

All three run against the Blood package in the repository root. The Rust suite remains
`cargo test --locked`.
