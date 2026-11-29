<#
.SYNOPSIS
  Builds Grif for Windows and packages it as a per-user installer (Inno Setup).

.DESCRIPTION
  Writes to dist\:
    Grif-<version>-windows-x64-setup.exe   per-user installer, no administrator rights
    SHA256SUMS.txt                         checksum of the setup

  The version comes from Cargo.toml and must be a strict SemVer release (MAJOR.MINOR.PATCH,
  e.g. 0.1.0). Releases are built with GRIF_RELEASE=1 so the installed copy enables update
  checks.

  Unless -NoPublish is given, the setup is published to the update feed (-UpdateFeed,
  dist\updates by default): the setup plus latest.json, which names it. An installed Grif
  reads that manifest and offers any strictly newer SemVer release (src/update.rs). The feed's
  path is built into the executable; `update_source` in the settings can point it elsewhere.

  The installer needs Inno Setup 6 (winget install JRSoftware.InnoSetup).

.PARAMETER SkipBuild
  Package the binary already in target\release instead of building it.

.PARAMETER UpdateFeed
  The folder installed copies look in for updates. Default: dist\updates.

.PARAMETER Notes
  One line on what changed, shown in the update notification.

.PARAMETER NoPublish
  Make the installer but leave the update feed as it is.

.PARAMETER Force
  Publish even when latest.json already holds the same or a newer version.

.EXAMPLE
  .\scripts\package-windows.ps1
.EXAMPLE
  .\scripts\package-windows.ps1 -SkipBuild -NoPublish
.EXAMPLE
  .\scripts\package-windows.ps1 -Notes "About window and app icon"
#>
[CmdletBinding()]
param(
    [switch]$SkipBuild,
    [string]$UpdateFeed,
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
if (-not $UpdateFeed) { $UpdateFeed = Join-Path $dist 'updates' }
$UpdateFeed = [IO.Path]::GetFullPath($UpdateFeed)

if (-not $SkipBuild) {
    Step "Compiling Grif $version (release)"
    # Read by the app at compile time (option_env!), so cargo rebuilds when they change.
    $env:GRIF_RELEASE = '1'
    $env:GRIF_UPDATE_SOURCE = $UpdateFeed
    try {
        cargo build --release --manifest-path "$root\Cargo.toml"
        if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
    } finally {
        Remove-Item Env:GRIF_RELEASE, Env:GRIF_UPDATE_SOURCE -ErrorAction SilentlyContinue
    }
} else {
    Write-Warning "Packaging the existing target\release\grif.exe; build it with GRIF_RELEASE=1 and GRIF_UPDATE_SOURCE set for an installed release."
}

$exe = Join-Path $release 'grif.exe'
if (-not (Test-Path $exe)) { throw "grif.exe not found in $release; run without -SkipBuild" }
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

if (-not $NoPublish) {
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
    $manifest = [ordered]@{
        version   = $version
        installer = $published
        size      = (Get-Item $setup).Length
        sha256    = (Get-FileHash -Algorithm SHA256 $setup).Hash.ToLower()
        notes     = ($Notes -replace '[\r\n]+', ' ')
    } | ConvertTo-Json
    # Written beside, then renamed over: a copy reading it never sees half a file.
    $tmp = Join-Path $UpdateFeed 'latest.json.tmp'
    [IO.File]::WriteAllText($tmp, $manifest + "`n", [Text.UTF8Encoding]::new($false))
    Move-Item -Force $tmp $latestPath
    # The three newest installers stay; older ones go.
    Get-ChildItem $UpdateFeed -Filter 'Grif-*-setup.exe' | Sort-Object LastWriteTime -Descending |
        Select-Object -Skip 3 | Remove-Item -Force
}

$sums = $outputs | ForEach-Object { "{0}  {1}" -f (Get-FileHash -Algorithm SHA256 $_).Hash.ToLower(), (Split-Path -Leaf $_) }
[IO.File]::WriteAllText((Join-Path $dist 'SHA256SUMS.txt'), ($sums -join "`n") + "`n", [Text.UTF8Encoding]::new($false))

Step "Done"
foreach ($file in $outputs) { "{0,-55} {1,8:N1} MB" -f (Split-Path -Leaf $file), ((Get-Item $file).Length / 1MB) }
