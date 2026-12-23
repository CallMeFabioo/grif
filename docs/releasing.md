# Releasing Grif for Windows

A public release consists of an annotated tag, release notes and three assets. Users download the
setup executable. Installed copies read `latest.json` and its detached Ed25519 signature,
`latest.json.sig`, before offering an update.

Use PowerShell in a clean checkout on Windows. Follow [Contributing](../CONTRIBUTING.md) for
the build tools. Packaging also needs [Inno Setup 6](https://jrsoftware.org/isinfo.php).
Publishing uses the GitHub CLI (`gh`) with access to the project. Stop if a command fails.

The packaging script builds the Blood version and needs `blood` on `PATH`. CI and the end-to-end suite
still test the Rust version. Until they have a Blood counterpart, run `blood check` and `blood test`, and
try the packaged app by hand. See the [migration notes](blood-migration.md).

## Prepare the candidate

Write the user-facing changes under `[Unreleased]` in [CHANGELOG.md](../CHANGELOG.md).
Review the diff and commit those notes. Choose `patch`, `minor`, `major` or an explicit
`MAJOR.MINOR.PATCH` version. The [bump script](../scripts/bump-version.ps1) updates the manifest,
lockfile and changelog. Leave the tag until the candidate passes validation.

```powershell
.\scripts\bump-version.ps1 patch -DryRun
.\scripts\bump-version.ps1 patch -Commit
git show --stat HEAD
git push origin main
```

## Validate the exact commit

Check the [Windows workflow](../.github/workflows/ci.yml) on the candidate commit. It runs formatting,
Cargo checks, Clippy, tests, both Tear models (2,000 runs each) and a release build.
The native desktop test runs locally. **It takes over the mouse and keyboard.** Quit other copies
of Grif and follow the [native test instructions](testing.md#native-windows-end-to-end-test).

```powershell
cargo build --locked --release
cargo build --locked --examples
target\debug\examples\e2e.exe --release
Get-Content proof\e2e\REPORT.md
```

Require passing CI and a fresh release report with `Result: 0 failure(s).` before tagging,
packaging or publishing. A missing secondary display may be skipped unless the changes touch
monitor selection, DPI, overlay placement or native capture. Those changes need a passing
secondary-display run. A `--primary-only` report is diagnostic. Keep local proof files private.

## Stage and review the signed assets

The signing key lives outside Git and CI, normally in `%APPDATA%\Grif-release\update-signing.key`.
`GRIF_SIGNING_KEY` can point to another file. Keep a secure backup. If the key is missing, restore
it from that backup. Existing installations trust only the public key in [src/update.blood](../src/update.blood)
(`RELEASE_PUBLIC_KEY`). Compare it with the output of these commands before signing.

```powershell
blood build grif.release.main -o release-tool.exe
.\release-tool.exe public
```

Replace the example summary with a one-line description for the update notification.
`-NoPublish` recreates `dist\github` locally, without creating a release or requiring a tag.

```powershell
.\scripts\package-windows.ps1 -GitHubRelease -NoPublish -Notes "Describe the change here"
Get-Content dist\github\notes.md
.\release-tool.exe check dist\github
if ($LASTEXITCODE -ne 0) { throw "Invalid update feed" }
$manifest = Get-Content -Raw dist\github\latest.json | ConvertFrom-Json
$setup = Join-Path 'dist\github' $manifest.installer
if ((Get-Item -LiteralPath $setup).Length -ne $manifest.size) { throw "Size mismatch" }
if ((Get-FileHash -Algorithm SHA256 -LiteralPath $setup).Hash -ne $manifest.sha256) { throw "SHA-256 mismatch" }
```

The [packaging script](../scripts/package-windows.ps1) builds the executable, checks its embedded
version and scans for local profile and checkout paths. It runs [Inno Setup](../packaging/windows/grif.iss)
and writes the installer and `SHA256SUMS.txt` under `dist`. Review the staged version, notes and
filename against the candidate. The feed reader verifies the signature. The last two checks verify
the setup bytes. A matching current version should report `up to date`.

## Publish the reviewed files

Use the same checkout, PowerShell session and staged files. Confirm that `HEAD` still matches the
tested commit and that the working tree is clean. If the candidate or files changed, repeat the
affected validation and review before publishing.

```powershell
git status --short --branch
git log -1 --oneline
$version = $manifest.version
$tag = "v$version"
git tag -a $tag -m "Release $tag"
git push origin $tag
gh release create $tag --verify-tag --title "Grif $version" --notes-file dist\github\notes.md `
    $setup dist\github\latest.json dist\github\latest.json.sig
```

Running `package-windows.ps1 -GitHubRelease -Notes "..."` without `-NoPublish` instead builds
a fresh installer and publishes immediately. It requires a pushed tag pointing at `HEAD`.
Use the staged commands above to publish the exact bytes you reviewed.

## Check the public release

1. Check the [latest release](https://github.com/CallMeFabioo/grif/releases/latest) without signing in.
   Confirm the notes and three assets. Compare the downloaded setup's size and SHA-256 to the manifest.
2. Run `.\release-tool.exe check` with no source argument. Confirm the expected
   version and a valid signature from GitHub.
3. In an older installed copy using the GitHub feed, choose **About Grif… → Check now**. Confirm
   the offered version, install it on a test machine, then verify the relaunched version and settings.
   Report this separately from signature verification and a same-version check.

## Other packaging modes

- `.\scripts\package-windows.ps1` builds a per-user installer that follows GitHub. It publishes nothing.
- `-UpdateFeed FOLDER` embeds the folder path in the build and publishes to that folder unless
  `-NoPublish` is present. Use it only for installations that can reach the folder. It cannot be
  combined with `-GitHubRelease`. See [configuration](configuration.md) for runtime overrides.

The manifest signature protects the update flow. The installer and `grif.exe` currently have no
Authenticode signature, so SmartScreen may warn on first install.
