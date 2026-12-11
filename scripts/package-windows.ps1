<#
.SYNOPSIS
  Builds Grif for Windows and packages it as a per-user installer (Inno Setup).

.DESCRIPTION
  Writes to dist\:
    Grif-<version>-windows-x64-setup.exe   per-user installer, no administrator rights
    SHA256SUMS.txt                         checksum of the setup

  The version comes from Cargo.toml and must be a strict SemVer release (MAJOR.MINOR.PATCH,
  e.g. 0.1.0). Releases are built with GRIF_RELEASE=1 so an installed copy can check for
  updates.

  By default the installer is safe to hand to someone else: no path from this computer is built
  into grif.exe (GRIF_UPDATE_SOURCE is cleared for the build), and the installed copy follows
  the project's GitHub releases (src/update.rs, GITHUB_FEED). `update_source` in its
  config.json can name another feed.

  With -GitHubRelease, that installer is also published as the GitHub release of the version's
  tag (vX.Y.Z, already pushed): the setup, latest.json, which names it, and latest.json.sig.

  With -UpdateFeed FOLDER, that folder's full path is built into grif.exe as its update feed
  instead and, unless -NoPublish is given, the setup is published there with latest.json and
  latest.json.sig. Only use it for copies that can reach that folder.

  Installed copies read latest.json only with a valid latest.json.sig, made with the release
  signing key (examples/release_sign.rs; GRIF_SIGNING_KEY or
  %APPDATA%\Grif-release\update-signing.key).

  The installer needs Inno Setup 6 (winget install JRSoftware.InnoSetup).

.PARAMETER SkipBuild
  Package the binary already in target\release instead of building it.

.PARAMETER UpdateFeed
  A folder installed copies look in for updates instead of GitHub, built into grif.exe and
  published to.

.PARAMETER GitHubRelease
  Publish the installer as the GitHub release of tag vX.Y.Z (gh CLI; the tag must be pushed).

.PARAMETER Notes
  One line on what changed, shown in the update notification.

.PARAMETER NoPublish
  With -GitHubRelease: stage the signed assets and notes in dist\github for review without
  requiring a tag or contacting GitHub.
  With -UpdateFeed: build the feed into grif.exe but leave the feed folder as it is.

.PARAMETER Force
  Publish even when latest.json already holds the same or a newer version.

.EXAMPLE
  .\scripts\package-windows.ps1
  An installer to share, updating from GitHub; nothing published.
.EXAMPLE
  .\scripts\package-windows.ps1 -GitHubRelease -Notes "Updates from GitHub"
  The same, published as the GitHub release of the current version.
.EXAMPLE
  .\scripts\package-windows.ps1 -UpdateFeed dist\updates -Notes "About window and app icon"
  An installer for this computer, updating from (and published to) dist\updates.
.EXAMPLE
  .\scripts\package-windows.ps1 -UpdateFeed \\nas\grif-updates -NoPublish
#>
[CmdletBinding()]
param(
    [switch]$SkipBuild,
    [string]$UpdateFeed,
    [switch]$GitHubRelease,
    [string]$Notes = '',
    [switch]$NoPublish,
    [switch]$Force
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot

function Step($message) { Write-Host "==> $message" -ForegroundColor Cyan }

function Parse-StrictSemVer([string]$v) {
    if ($v -notmatch '^(\d+)\.(\d+)\.(\d+)$') { return $null }
    return [int[]]@([int]$Matches[1], [int]$Matches[2], [int]$Matches[3])
}

function Compare-SemVer([int[]]$a, [int[]]$b) {
    for ($i = 0; $i -lt 3; $i++) {
        if ($a[$i] -ne $b[$i]) { return $a[$i].CompareTo($b[$i]) }
    }
    return 0
}

# The version and target folder, from Cargo itself.
$metadata = cargo metadata --no-deps --format-version 1 --manifest-path "$root\Cargo.toml" | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw "cargo metadata failed" }
$version = ($metadata.packages | Where-Object name -eq 'grif').version
$parsedVersion = Parse-StrictSemVer $version
if (-not $parsedVersion) {
    throw "Version '$version' must be a strict SemVer release (MAJOR.MINOR.PATCH, e.g. 0.1.0)."
}
$versionNumeric = "$($parsedVersion[0]).$($parsedVersion[1]).$($parsedVersion[2])"
$release = Join-Path $metadata.target_directory 'release'
$name = "Grif-$version-windows-x64"
$dist = Join-Path $root 'dist'
# The feed is opt-in: a path is built into grif.exe only when one is named here.
$hasFeed = -not [string]::IsNullOrWhiteSpace($UpdateFeed)
if ($hasFeed) { $UpdateFeed = [IO.Path]::GetFullPath($UpdateFeed) }
if ($GitHubRelease -and $hasFeed) {
    throw "-GitHubRelease publishes the installer that follows GitHub; it cannot be combined with -UpdateFeed."
}
if ($GitHubRelease) {
    if ([string]::IsNullOrWhiteSpace($Notes)) { throw "-GitHubRelease needs -Notes: one line shown in the update notification." }
}
if ($GitHubRelease -and -not $NoPublish) {
    if (-not (Get-Command gh -ErrorAction SilentlyContinue)) { throw "The GitHub CLI (gh) is required for -GitHubRelease." }
    $tag = "v$version"
    git -C $root rev-parse -q --verify "refs/tags/$tag" | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "Tag $tag does not exist; run .\scripts\bump-version.ps1 with -Tag and push it." }
    $head = (git -C $root rev-parse HEAD).Trim()
    $tagged = (git -C $root rev-parse "$tag^{commit}").Trim()
    if ($head -ne $tagged) { throw "HEAD is not $tag; check out the tagged commit to publish it." }
}

# latest.json for a published setup, signed with the release key: installed copies read it only
# with a valid latest.json.sig beside it.
function Write-SignedManifest([string]$folder, [string]$setupPath) {
    $manifest = [ordered]@{
        version   = $version
        installer = Split-Path -Leaf $setupPath
        size      = (Get-Item $setupPath).Length
        sha256    = (Get-FileHash -Algorithm SHA256 $setupPath).Hash.ToLower()
        notes     = ($Notes -replace '[\r\n]+', ' ')
    } | ConvertTo-Json
    $staged = Join-Path $folder 'latest.json.new'
    [IO.File]::WriteAllText($staged, $manifest + "`n", [Text.UTF8Encoding]::new($false))
    cargo run -q --manifest-path "$root\Cargo.toml" --example release_sign -- sign $staged | Out-Host
    if ($LASTEXITCODE -ne 0) { Remove-Item -Force $staged; throw "signing latest.json failed" }
    # Signature first, then the manifest: a copy reading the feed meanwhile sees the old pair or
    # a new signature that fails and is retried later, never an unsigned manifest it accepts.
    Move-Item -Force "$staged.sig" (Join-Path $folder 'latest.json.sig')
    Move-Item -Force $staged (Join-Path $folder 'latest.json')
}

if (-not $SkipBuild) {
    Step "Compiling Grif $version (release)"
    # Read by the app at compile time (option_env!), so cargo rebuilds when they change. Both are
    # set or cleared here, so a value left in this shell never reaches the build.
    $saved = @{ GRIF_RELEASE = $env:GRIF_RELEASE; GRIF_UPDATE_SOURCE = $env:GRIF_UPDATE_SOURCE }
    $env:GRIF_RELEASE = '1'
    if ($hasFeed) {
        Write-Host "    update feed built in: $UpdateFeed"
        $env:GRIF_UPDATE_SOURCE = $UpdateFeed
    } else {
        Write-Host "    update feed: GitHub releases (pass -UpdateFeed for a folder instead)"
        Remove-Item Env:GRIF_UPDATE_SOURCE -ErrorAction SilentlyContinue
    }
    # Panic messages carry source paths; without remapping, those of dependencies and std name
    # this computer's profile (C:\Users\<you>\.cargo, \.rustup). rustc applies the last
    # matching prefix, so the profile catch-all comes first. Added to .cargo/config.toml's
    # target rustflags (crt-static): Cargo joins --config arrays with the file's.
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
    $rustupHome = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { Join-Path $env:USERPROFILE '.rustup' }
    $remaps = @(
        @($env:USERPROFILE, '~'), @($cargoHome, 'cargo'), @($rustupHome, 'rustup'), @($root, 'grif')
    ) | ForEach-Object {
        $from = [IO.Path]::GetFullPath($_[0]).TrimEnd('\')
        if ($from.Contains("'")) { throw "cannot remap a path with a quote: $from" }
        "'--remap-path-prefix', '$from=$($_[1])'"
    }
    $rustflags = "target.x86_64-pc-windows-msvc.rustflags=[$($remaps -join ', ')]"
    try {
        cargo build --release --manifest-path "$root\Cargo.toml" --config $rustflags
        if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
    } finally {
        foreach ($var in $saved.Keys) {
            if ($null -eq $saved[$var]) { Remove-Item "Env:$var" -ErrorAction SilentlyContinue }
            else { Set-Item "Env:$var" $saved[$var] }
        }
    }
} else {
    Write-Warning "Packaging the existing target\release\grif.exe; build it with GRIF_RELEASE=1 (and GRIF_UPDATE_SOURCE only for a copy that should read a feed)."
}

$exe = Join-Path $release 'grif.exe'
if (-not (Test-Path $exe)) { throw "grif.exe not found in $release; run without -SkipBuild" }
# An installer to share must not carry this computer's paths (the profile names the user).
# With -UpdateFeed the feed's path is in it on purpose, so only a feedless build is checked.
if (-not $hasFeed) {
    $bytes = [IO.File]::ReadAllBytes($exe)
    $texts = @(
        [Text.Encoding]::GetEncoding(28591).GetString($bytes),
        [Text.Encoding]::Unicode.GetString($bytes),
        [Text.Encoding]::Unicode.GetString($bytes, 1, $bytes.Length - 1)
    )
    foreach ($path in @($env:USERPROFILE, $root)) {
        foreach ($text in $texts) {
            if ($text.IndexOf($path, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
                throw "grif.exe contains '$path'; rebuild without -SkipBuild (the build remaps local paths)"
            }
        }
    }
}
# The version resource build.rs embedded must match Cargo.toml (the release is GUI subsystem,
# so there is no `grif --version` output to read).
$printed = (Get-Item $exe).VersionInfo.FileVersion
if ($printed -ne $version) {
    throw "target\release\grif.exe reports '$printed', expected '$version'; run without -SkipBuild"
}

# The files the installer holds, staged once.
$stage = Join-Path $dist "$name-setup-files"
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force $stage | Out-Null
Copy-Item $exe $stage
Copy-Item "$root\README.md", "$root\LICENSE", "$root\THIRD-PARTY-NOTICES.md", "$root\CHANGELOG.md" $stage

$iscc = @(
    (Get-Command iscc.exe -ErrorAction SilentlyContinue).Source,
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
    "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
if (-not $iscc) {
    throw "Inno Setup 6 not found. Install it with: winget install JRSoftware.InnoSetup"
}

Step "Building the installer"
& $iscc /Q "/DAppVersion=$version" "/DAppVersionNumeric=$versionNumeric" "/DSourceDir=$stage" "/DOutputDir=$dist" `
    "/DIconFile=$root\assets\grif.ico" "$root\packaging\windows\grif.iss"
if ($LASTEXITCODE -ne 0) { throw "ISCC failed ($LASTEXITCODE)" }
Remove-Item -Recurse -Force $stage

$setup = Join-Path $dist "$name-setup.exe"
if (-not (Test-Path $setup)) { throw "the installer was not written to $setup" }
$outputs = @($setup)

if ($GitHubRelease) {
    $out = Join-Path $dist 'github'
    if (Test-Path $out) { Remove-Item -Recurse -Force $out }
    New-Item -ItemType Directory -Force $out | Out-Null
    Copy-Item $setup $out
    Write-SignedManifest $out (Join-Path $out (Split-Path -Leaf $setup))
    # Release notes: this version's section of CHANGELOG.md.
    $changelog = [IO.File]::ReadAllText("$root\CHANGELOG.md")
    $section = [regex]::Match($changelog, "(?ms)^## \[$([regex]::Escape($version))\][^\n]*\n(.*?)(?=^## \[|\z)")
    $notesFile = Join-Path $out 'notes.md'
    $body = if ($section.Success) { $section.Groups[1].Value.Trim() } else { $Notes }
    [IO.File]::WriteAllText($notesFile, $body + "`n", [Text.UTF8Encoding]::new($false))
    if ($NoPublish) {
        Step "Signed release ready for review in $out (not published)"
    } else {
        Step "Publishing $tag as a GitHub release"
        gh release create $tag --verify-tag --title "Grif $version" --notes-file $notesFile `
            (Join-Path $out (Split-Path -Leaf $setup)) (Join-Path $out 'latest.json') (Join-Path $out 'latest.json.sig')
        if ($LASTEXITCODE -ne 0) { throw "gh release create failed" }
    }
} elseif (-not $hasFeed) {
    Write-Host "    not published (pass -GitHubRelease or -UpdateFeed to publish)"
} elseif ($NoPublish) {
    Write-Host "    not published (-NoPublish); the feed built in is $UpdateFeed"
} else {
    $latestPath = Join-Path $UpdateFeed 'latest.json'
    if (-not $Force -and (Test-Path $latestPath)) {
        $existing = Get-Content $latestPath -Raw | ConvertFrom-Json
        $parsedExisting = Parse-StrictSemVer $existing.version
        if ($parsedExisting -and (Compare-SemVer $parsedVersion $parsedExisting) -le 0) {
            throw "Feed already publishes $($existing.version) (cannot publish $version without bumping the version first; use .\scripts\bump-version.ps1 or pass -Force)."
        }
    }
    Step "Publishing $version to the update feed ($UpdateFeed)"
    New-Item -ItemType Directory -Force $UpdateFeed | Out-Null
    $published = Split-Path -Leaf $setup
    Copy-Item $setup (Join-Path $UpdateFeed $published) -Force
    Write-SignedManifest $UpdateFeed (Join-Path $UpdateFeed $published)
    # The three newest installers stay; older ones go.
    Get-ChildItem $UpdateFeed -Filter 'Grif-*-setup.exe' | Sort-Object LastWriteTime -Descending |
        Select-Object -Skip 3 | Remove-Item -Force
}

$sums = $outputs | ForEach-Object { "{0}  {1}" -f (Get-FileHash -Algorithm SHA256 $_).Hash.ToLower(), (Split-Path -Leaf $_) }
[IO.File]::WriteAllText((Join-Path $dist 'SHA256SUMS.txt'), ($sums -join "`n") + "`n", [Text.UTF8Encoding]::new($false))

Step "Done"
foreach ($file in $outputs) { "{0,-55} {1,8:N1} MB" -f (Split-Path -Leaf $file), ((Get-Item $file).Length / 1MB) }
