# Releasing Grif

A public release consists of an annotated tag, release notes, three assets for Windows and a
[disk image for macOS](#macos-package). Users download the setup executable or the disk image. Installed copies on Windows read `latest.json` and its detached Ed25519 signature,
`latest.json.sig`, before offering an update.

Use PowerShell in a clean checkout on Windows. Follow [Contributing](../CONTRIBUTING.md) for
the build tools. Packaging also needs [Inno Setup 6](https://jrsoftware.org/isinfo.php).
Publishing uses the GitHub CLI (`gh`) with access to the project. Stop if a command fails.

Everything below uses the [release tool](../src/release.blood), run from the root of the checkout:

```powershell
blood build grif.release.main -o release-tool.exe
```

## Prepare the candidate

Write the user-facing changes under `[Unreleased]` in [CHANGELOG.md](../CHANGELOG.md).
Review the diff and commit those notes. Choose `patch`, `minor`, `major` or an explicit
`MAJOR.MINOR.PATCH` version. `bump` updates the manifest,
the version the app shows and the changelog. Leave the tag until the candidate passes validation.

```powershell
.\release-tool.exe bump patch --dry-run
.\release-tool.exe bump patch --commit
git show --stat HEAD
git push origin main
```

## Validate the exact commit

Check the [Windows workflow](../.github/workflows/ci.yml) on the candidate commit. It runs the
[required checks](testing.md#required-checks), builds the installer and starts the program.
The rest of the [desktop tests](testing.md#desktop-tests) run locally, against the packaged program.
**They take over the mouse and keyboard.**

```powershell
blood build grif.release.main -o release-tool.exe
.\release-tool.exe package
Push-Location tests\desktop
blood build desktop.main -o desktop-tests.exe
.\desktop-tests.exe ..\..\dist\build\grif.exe --input
Pop-Location
```

Require passing CI and `0 failed, 0 skipped` before tagging or publishing. Changes to monitor selection,
DPI, overlay placement or native capture also need a run by hand on a second monitor.

## Stage and review the signed assets

The signing key lives outside Git and CI, normally in `%APPDATA%\Grif-release\update-signing.key`.
`GRIF_SIGNING_KEY` can point to another file. Keep a secure backup. If the key is missing, restore
it from that backup. Existing installations trust only the public key in [src/update.blood](../src/update.blood)
(`RELEASE_PUBLIC_KEY`). Compare it with the output of this command before signing.

```powershell
.\release-tool.exe public
```

Replace the example summary with a one-line description for the update notification.
`--no-publish` recreates `dist\github` locally, without creating a release or requiring a tag.

```powershell
.\release-tool.exe package --github --no-publish --notes "Describe the change here"
Get-Content dist\github\notes.md
.\release-tool.exe check dist\github
if ($LASTEXITCODE -ne 0) { throw "Invalid update feed" }
$manifest = Get-Content -Raw dist\github\latest.json | ConvertFrom-Json
$setup = Join-Path 'dist\github' $manifest.installer
if ((Get-Item -LiteralPath $setup).Length -ne $manifest.size) { throw "Size mismatch" }
if ((Get-FileHash -Algorithm SHA256 -LiteralPath $setup).Hash -ne $manifest.sha256) { throw "SHA-256 mismatch" }
```

[`package`](../src/release_package.blood) builds the executable, checks its embedded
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
    $setup dist\github\latest.json dist\github\latest.json.sig "dist\Grif-$version-macos-arm64.dmg"
```

Running `release-tool.exe package --github --notes "..."` without `--no-publish` instead builds
a fresh installer and publishes immediately. It requires a pushed tag pointing at `HEAD`.
Use the staged commands above to publish the exact bytes you reviewed.

## Check the public release

1. Check the [latest release](https://github.com/CallMeFabioo/grif/releases/latest) without signing in.
   Confirm the notes and four assets. Compare the downloaded setup's size and SHA-256 to the manifest.
2. Run `.\release-tool.exe check` with no source argument. Confirm the expected
   version and a valid signature from GitHub.
3. In an older installed copy using the GitHub feed, choose **About Grif… → Check now**. Confirm
   the offered version, install it on a test machine, then verify the relaunched version and settings.
   Report this separately from signature verification and a same-version check.

## Other packaging modes

- `.\release-tool.exe package` builds a per-user installer that follows GitHub. It publishes nothing.
- `--feed FOLDER` embeds the folder path in the build and publishes to that folder unless
  `--no-publish` is present. Use it only for installations that can reach the folder. It cannot be
  combined with `--github`. See [configuration](configuration.md) for runtime overrides.

The manifest signature protects the update flow. The installer and `grif.exe` currently have no
Authenticode signature, so SmartScreen may warn on first install.

## macOS package

Build the disk image at the tagged commit, record with it once, and add it to the same release. It needs a
Mac with Apple Silicon, Blood 0.0.19 and Apple's Command Line Tools. Run `blood pkg lock` first, as explained in
[Testing](testing.md#on-macos).

```sh
blood build grif.release_mac.main -o release-tool
./release-tool package
```

[`package`](../src/release_package_mac.blood) writes `dist/Grif-<version>-macos-arm64.dmg` and
`dist/SHA256SUMS.txt`. The image holds `Grif.app` and a link to the Applications folder. The tool refuses a
program with paths of this computer, with libraries that macOS does not include, or built for another
system version than [`Info.plist`](../packaging/macos/Info.plist) names.

The app is signed ad hoc, without an Apple Developer ID:

- macOS blocks a downloaded copy the first time. Allow it in **System Settings → Privacy & Security →
  Open Anyway**.
- Each build is another program to macOS, so the Screen Recording permission has to be given again.
- The app does not update itself, and **About Grif…** says so.
