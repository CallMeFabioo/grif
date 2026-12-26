# Testing Grif

Use PowerShell from the repository root. Start with the [test matrix](#test-matrix).

## Required checks

Run these for any change in `src`, `native/` or `package.blood`. [CI](../.github/workflows/ci.yml) runs
them too, then builds the installer and runs the desktop tests that its small screen allows. On macOS, CI
runs the check and the tests, builds the disk image, and starts and quits the app. It records nothing there.

```powershell
blood pkg fetch     # once, and after package.lock changes
blood check
blood test
blood lint
```

`blood test` covers the state machine, geometry, timing, queue limits, output files, GIF encoding and
decoding, settings, update manifests, and windows without a screen. It uses synthetic frames and folders of
its own. Four files try random cases and shrink a failure to its shortest form:

- `src/controller_tests.blood` sends clicks, keys and late or failed background answers to the controller in
  any order, and checks that the windows and the live capture always match the session.
- `pkg/capture/src/frames_tests.blood` delivers frames, resizes and endings at any moment of a wait, and checks
  what the wait promises.
- `src/pipeline_tests.blood` records random frames into real files, with small queues, long still stretches
  and names already in use, then decodes each GIF to check its time, order and files.
- `src/selector.blood` drags an area and presses Tab over random layouts of displays, and checks that the area stays
  whole on one display and keeps its size and masks. It also tries the rule for moving an area by itself, which
  a drag in the ready state shares. The displays are simulated.

A failure prints a `bt1_...` replay token. Keep it when reporting the failure.

### On macOS

The desktop tests are for Windows only. On a Mac with Apple Silicon and Blood 0.0.23, check and record with:

```sh
blood pkg fetch
blood check
blood build grif.record.main --release -o grif-record
./grif-record --record-region 0,0,640,400 --seconds 3 --output-dir .
```

macOS asks for the Screen Recording permission first. It belongs to the program that starts the recorder,
such as the terminal.

`grif.main` builds there too, but macOS refuses notifications and opening at login outside an app bundle.
The [macOS package](releasing.md#macos-package) has one, in `dist/build/disk/Grif.app`. Use `./release-tool package --ad-hoc` for an unsigned-by-the-project smoke build.
It has no update checks. For release validation, install a signed build in a separate writable
folder, point an isolated `GRIF_CONFIG` at a signed folder feed, and use **About → Install**
twice with successively newer DMGs. Check the relaunched version, settings and a real recording.
Repeat with a corrupted download and a differently signed bundle. Both must leave the current app intact.

### Lint

`blood lint` exits 1 because of `unwired_export` warnings and style advice. Any other warning is a
regression, and CI fails on it.

## Desktop tests

The package in [`tests/desktop`](../tests/desktop) starts a built `grif.exe`, uses its windows and decodes
the GIFs it saves. It needs Windows 11 with a main screen of 1920 × 1080 or more at 100%. Grif records a
checkered window that the tests open, never your screen, and runs with settings, a folder and a shortcut of
its own. An installed Grif can stay open, but do not run `blood test` at the same time: both register the
same kind of shortcut.

```powershell
blood build grif.main --release -o grif-blood.exe
Push-Location tests\desktop
blood pkg fetch
blood build desktop.main -o desktop-tests.exe
.\desktop-tests.exe ..\..\grif-blood.exe                 # about a minute and a half
.\desktop-tests.exe ..\..\grif-blood.exe --input         # also the tests that use the mouse and keyboard
.\desktop-tests.exe ..\..\grif-blood.exe -k "countdown"  # only the tests whose name has this
Pop-Location
```

Without `--input`, clicks are posted to Grif's own windows, so you can keep the mouse. With it, each of the
last five tests waits until nobody has used the computer for five seconds, then **takes over the mouse and
keyboard** for a few seconds. Leave the computer alone until it ends.

The program prints one line a test and exits 1 when one failed, 2 when it was called wrongly. A skipped test
says why. After changing the layout of a window, update the positions at the top of `src/cases.blood`.

### What they do not cover

Check these by hand when a change touches them, and say in the pull request what you tried:

- a second monitor, a negative monitor origin, and scales other than 100%;
- selecting on each monitor, dragging an area between them in the selector and while ready, Tab, and Esc after a click on another monitor;
- a resolution change while recording: the recording stops and is saved;
- click and zoom effects from real clicks;
- a real restart of Explorer (the tests send its message), Windows 10, Narrator and NVDA.

## Icon

The tray and About icons use the drawing in `src/icon.blood`, and `blood test` compares it with
`assets/grif.ico`. After changing the drawing, write the file again. Refresh the 128 px PNG in
`docs/grif.png` from it as well.

```powershell
blood build grif.release.main -o release-tool.exe
.\release-tool.exe icon assets\grif.ico
```

## Pictures in the documentation

[`demo.gif`](demo.gif) is the 480 × 320 output of Grif recording a window of known colors in a native
test. The 5.77-second GIF preserves the final pause and excludes the selector and recording controls.

![Native recording of the color fixture](demo.gif)

The [README walkthrough](walkthrough.gif) is an illustration. It combines a fictional checklist with
drawings of Grif's selector, recording indicator and result window. The surrounding illustration shows
controls that Grif excludes from recordings. Both were made with the Rust version.

## Test matrix

| Change area | Required evidence |
| --- | --- |
| Session flow in `session` or `controller` | The required checks |
| Capture or GIF path in `capture`, `pipeline`, `timeline`, `encoder`, `gif_writer`, `replay` or `output` | The required checks and the desktop tests |
| Windows, input, tray or shortcut, in `app`, `tray`, `selector`, `indicator`, `ui_*`, `*_view` or `native/` | The required checks and the desktop tests with `--input` |
| Monitor selection, DPI or overlay placement | The same, and a run by hand on a second monitor |
| Another version of Blood or of a package | The required checks and the desktop tests with `--input` |
| Documentation or packaging scripts | The relevant checks |
| A release | Passing CI and the desktop tests with `--input` against the packaged `dist\build\grif.exe` |
