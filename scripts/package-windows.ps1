<#
.SYNOPSIS
  Builds Grif for Windows and packages it as a per-user installer (Inno Setup).

.DESCRIPTION
  Writes to dist\:
    Grif-<version>-windows-x64-setup.exe   per-user installer, no administrator rights
    SHA256SUMS.txt                         checksum of the setup

  The version comes from package.blood and must be a strict SemVer release (MAJOR.MINOR.PATCH,
  e.g. 0.1.0). Releases are built from a copy of the sources in dist\build whose
  src\build_info.blood says so; only such a copy, once installed, checks for updates.

  By default the installer is safe to hand to someone else: no path from this computer is built
  into grif.exe, and the installed copy follows the project's GitHub releases
  (src/update.blood, GITHUB_FEED). `update_source` in its
  config.json can name another feed.

  With -GitHubRelease, that installer is also published as the GitHub release of the version's
  tag (vX.Y.Z, already pushed): the setup, latest.json, which names it, and latest.json.sig.

  With -UpdateFeed FOLDER, that folder's full path is built into grif.exe as its update feed
  instead and, unless -NoPublish is given, the setup is published there with latest.json and
  latest.json.sig. Only use it for copies that can reach that folder.

  Installed copies read latest.json only with a valid latest.json.sig, made with the release
  signing key (src/release.blood; GRIF_SIGNING_KEY or
  %APPDATA%\Grif-release\update-signing.key).

  Needs Blood and Inno Setup 6 (winget install JRSoftware.InnoSetup).

.PARAMETER SkipBuild
  Package the binary already in dist\build instead of building it.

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

# The version, which the app has to repeat: Blood's own is not visible to it.
function Read-Version([string]$file, [string]$pattern) {
    $match = [regex]::Match([IO.File]::ReadAllText((Join-Path $root $file)), $pattern)
    if (-not $match.Success) { throw "no version in $file" }
    return $match.Groups[1].Value
}
$version = Read-Version 'package.blood' '(?m)^\s*version:\s*"([^"]+)"'
$appVersion = Read-Version 'src\version.blood' 'GRIF_VERSION: str = "([^"]+)"'
if ($version -ne $appVersion) {
    throw "package.blood says $version but src\version.blood says $appVersion; use .\scripts\bump-version.ps1."
}
$parsedVersion = Parse-StrictSemVer $version
if (-not $parsedVersion) {
    throw "Version '$version' must be a strict SemVer release (MAJOR.MINOR.PATCH, e.g. 0.1.0)."
}
$versionNumeric = "$($parsedVersion[0]).$($parsedVersion[1]).$($parsedVersion[2])"
$name = "Grif-$version-windows-x64"
$dist = Join-Path $root 'dist'
$build = Join-Path $dist 'build'
$exe = Join-Path $build 'grif.exe'
$tool = Join-Path $build 'release-tool.exe'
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
    & $tool sign $staged | Out-Host
    if ($LASTEXITCODE -ne 0) { Remove-Item -Force $staged; throw "signing latest.json failed" }
    # Signature first, then the manifest: a copy reading the feed meanwhile sees the old pair or
    # a new signature that fails and is retried later, never an unsigned manifest it accepts.
    Move-Item -Force "$staged.sig" (Join-Path $folder 'latest.json.sig')
    Move-Item -Force $staged (Join-Path $folder 'latest.json')
}

if (-not $SkipBuild) {
    Step "Compiling Grif $version (release)"
    if (-not (Get-Command blood -ErrorAction SilentlyContinue)) { throw "blood not found; see CONTRIBUTING.md" }
    # A copy, so that the checkout never holds a release build's settings.
    if (Test-Path $build) { Remove-Item -Recurse -Force $build }
    $sources = Join-Path $build 'sources'
    New-Item -ItemType Directory -Force $sources | Out-Null
    Copy-Item "$root\package.blood", "$root\package.lock" $sources
    Copy-Item -Recurse "$root\native" $sources
    New-Item -ItemType Directory -Force "$sources\assets" | Out-Null
    Copy-Item -Recurse "$root\assets\fonts" "$sources\assets"
    foreach ($file in Get-ChildItem "$root\src" -Recurse -Filter '*.blood') {
        $to = Join-Path $sources ('src' + $file.FullName.Substring((Join-Path $root 'src').Length))
        New-Item -ItemType Directory -Force (Split-Path -Parent $to) | Out-Null
        Copy-Item -LiteralPath $file.FullName $to
    }
    if ($hasFeed) { Write-Host "    update feed built in: $UpdateFeed" }
    else { Write-Host "    update feed: GitHub releases (pass -UpdateFeed for a folder instead)" }
    $feedText = if ($hasFeed) { $UpdateFeed.Replace('\', '\\').Replace('$', '\$').Replace('"', '\"') } else { '' }
    $infoFile = Join-Path $sources 'src\build_info.blood'
    $info = [IO.File]::ReadAllText($infoFile)
    $packaged = $info.Replace('BUILD_PACKAGED: bool = false', 'BUILD_PACKAGED: bool = true').Replace(
        'BUILD_UPDATE_FEED: str = ""', "BUILD_UPDATE_FEED: str = `"$feedText`"")
    if (-not $packaged.Contains('BUILD_PACKAGED: bool = true') -or -not $packaged.Contains("BUILD_UPDATE_FEED: str = `"$feedText`"")) {
        throw "src\build_info.blood does not have the lines this script replaces"
    }
    [IO.File]::WriteAllText($infoFile, $packaged, [Text.UTF8Encoding]::new($false))
    Push-Location $sources
    try {
        # A database of its own: an old one can produce a broken program without an error.
        blood --db "$build\blood-db" build grif.main --release -o $exe
        if ($LASTEXITCODE -ne 0) { throw "blood build failed" }
        blood --db "$build\blood-db" build grif.release.main --release -o $tool
        if ($LASTEXITCODE -ne 0) { throw "blood build failed for the release tool" }
    } finally { Pop-Location }
    & "$PSScriptRoot\stamp-exe.ps1" -Exe $exe -Version $version
} else {
    Write-Warning "Packaging the existing dist\build\grif.exe."
}

if (-not (Test-Path $exe)) { throw "grif.exe not found in $build; run without -SkipBuild" }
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
                throw "grif.exe contains '$path'; do not share this build"
            }
        }
    }
}
# grif.exe is a windowed program, so there is no version output to read.
$printed = (Get-Item $exe).VersionInfo.FileVersion
if ($printed -ne $version) {
    throw "$exe reports '$printed', expected '$version'; run without -SkipBuild"
}
# A PC without the Visual C++ runtime must be able to start it.
if ([Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($exe)) -match '(?i)(vcruntime|msvcp)\d+\.dll') {
    throw "grif.exe needs $($Matches[0]), which Windows does not include"
}

# The files the installer holds, staged once.
$stage = Join-Path $dist "$name-setup-files"
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force $stage | Out-Null
Copy-Item $exe $stage
Copy-Item "$root\README.md", "$root\LICENSE", "$root\THIRD-PARTY-NOTICES.md", "$root\CHANGELOG.md", "$root\assets\fonts\Inter-LICENSE.txt" $stage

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
