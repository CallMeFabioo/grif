# Contributing to Grif

Grif is a Windows desktop application. It is written in [Blood](https://github.com/anomalyco/blood), with its Windows calls in `native/grif_win.c`. A global shortcut opens a region selector, the selected area is recorded locally, and the result is written as a GIF.

Start with the project map and the current evidence before changing code.

- [Architecture](docs/architecture.md) describes the module boundaries and data flow.
- [Configuration](docs/configuration.md) describes settings, paths, and update controls.
- [Testing](docs/testing.md) lists the checks, native Windows tests, and release gate.
- [Releasing](docs/releasing.md) covers versioning, packaging, signing, and publication.
- [FINDINGS.md](FINDINGS.md) separates facts verified in code from proposals and pending validation.
- [PLAN.md](PLAN.md) records the current implementation plan.

## Scope and platform

Windows 11 x64 is the validated platform. The installer accepts Windows 10 version 2004 or later on x64, but runtime validation on Windows 10 remains pending. Each session records one region on one monitor.

Grif works locally. Do not add uploads, telemetry, accounts, a remote backend, or new network calls. The authorized update check uses HTTPS for the project's GitHub release manifest, signature, and installer when enabled. Keep the update signing secret outside the repository.

Review licenses before adding dependencies. `gifski` is AGPL-licensed and is not the default encoder.

## Before changing code

- Read `AGENTS.md` and the relevant section of `FINDINGS.md`.
- Inspect `git status` and preserve unrelated work.
- Keep UI, session control, Windows capture, GIF encoding, output, and settings responsibilities separate.
- Use the explicit session phases and session identities already defined by the application.
- Keep capture and encoding off the UI thread. Preserve timestamps, crop before storing frames, and enforce the queue and memory limits.
- Treat logical UI points, global physical desktop pixels, and monitor-local pixels as separate coordinate spaces.
- Keep temporary output private until finalization succeeds. Never log screen contents or frames.

## Local setup

Install LLVM and the Visual Studio Build Tools with Desktop development with C++, then follow Blood's
[Windows guide](https://github.com/anomalyco/blood/blob/HEAD/docs/windows-bootstrap.md). Blood has no
ready-made Windows download yet, so the guide builds it from source. Grif is developed with Blood 0.0.19;
[CI](.github/workflows/ci.yml) names the exact commit.

Use PowerShell to build and launch a checkout. Quit any running copy of Grif first.

```powershell
git clone https://github.com/CallMeFabioo/grif.git
cd grif
blood pkg fetch
blood check
blood test
blood build grif.main --release -o grif-blood.exe
.\grif-blood.exe
```

A build from a checkout does not update itself. It needs no Visual C++ Redistributable.

The [release tool](src/release.blood) builds the installer with `release-tool.exe package`, which also needs [Inno Setup 6](https://jrsoftware.org/isinfo.php).

## Validation and handoff

Run the checks required by the change in [Testing](docs/testing.md). Report the exact commands, their results, and any blocked native validation. A passing `blood check` does not establish graphical or capture behavior.

Changes to monitor selection, DPI, overlay placement or native capture also need a run by hand on a second monitor. Releases require passing CI and the desktop tests, with `--input`, against the packaged program.

## Pull requests

For bug reports, include the steps to reproduce, expected behavior, Windows version and display scale. **About Grif… → Copy version** includes local paths. Review and redact them before posting.

Keep pull requests focused. Explain the user-visible behavior, the files changed, the evidence collected, and any remaining risk. Do not include personal recordings, screenshots, temporary files, dumps, signing keys, or generated proof output in a commit.
