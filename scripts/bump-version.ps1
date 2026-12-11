<#
.SYNOPSIS
  Bumps Grif's strict SemVer version in Cargo.toml, Cargo.lock and CHANGELOG.md.

.DESCRIPTION
  Reads [package].version from Cargo.toml and updates it to the next patch, minor, major, or an
  explicit MAJOR.MINOR.PATCH version. Syncs Cargo.lock and moves the [Unreleased] section in
  CHANGELOG.md under the new version heading with today's date.

  The end-to-end test on real Windows is the release gate (README, "Which test a change needs"):
  run `target\debug\examples\e2e.exe --release` before tagging or packaging. This script does not
  run it, since it takes over the mouse and keyboard, but it warns when proof\e2e\REPORT.md is
  missing, failed, or came from a debug build.

.PARAMETER Target
  One of: patch, minor, major, or an explicit strict SemVer version (e.g. 0.2.0).

.PARAMETER DryRun
  Print what would change without writing any files or running git commands.

.PARAMETER Commit
  Stage Cargo.toml, Cargo.lock and CHANGELOG.md and create a release commit (chore: release vX.Y.Z).

.PARAMETER Tag
  Create an annotated git tag vX.Y.Z (implies -Commit).

.PARAMETER Force
  Allow setting a version that is not strictly greater than the current version.

.EXAMPLE
  .\scripts\bump-version.ps1 patch -DryRun
.EXAMPLE
  .\scripts\bump-version.ps1 minor -Commit -Tag
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true, Position = 0)]
    [string]$Target,
    [switch]$DryRun,
    [switch]$Commit,
    [switch]$Tag,
    [switch]$Force
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$cargoToml = Join-Path $root 'Cargo.toml'
$changelog = Join-Path $root 'CHANGELOG.md'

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

$tomlText = [IO.File]::ReadAllText($cargoToml)
$verMatch = [regex]::Match($tomlText, '(?ms)(\[package\][^\[]*?version\s*=\s*")([^"]+)(")')
if (-not $verMatch.Success) {
    throw "Could not find [package].version in $cargoToml"
}
$current = $verMatch.Groups[2].Value
$curParts = Parse-StrictSemVer $current
if (-not $curParts) {
    throw "Current version '$current' in Cargo.toml is not strict SemVer (MAJOR.MINOR.PATCH)."
}

$next = switch ($Target.ToLowerInvariant()) {
    'patch' { "$($curParts[0]).$($curParts[1]).$($curParts[2] + 1)" }
    'minor' { "$($curParts[0]).$($curParts[1] + 1).0" }
    'major' { "$($curParts[0] + 1).0.0" }
    default { $Target }
}

$nextParts = Parse-StrictSemVer $next
if (-not $nextParts) {
    throw "Target '$Target' must be 'patch', 'minor', 'major', or a strict SemVer version (MAJOR.MINOR.PATCH)."
}
if (-not $Force -and (Compare-SemVer $nextParts $curParts) -le 0) {
    throw "New version $next must be strictly greater than current version $current (pass -Force to override)."
}

$today = (Get-Date).ToString('yyyy-MM-dd')

# Release gate reminder: the end-to-end report must come from the release build with no failures.
$e2eReport = Join-Path $root 'proof\e2e\REPORT.md'
if (-not (Test-Path $e2eReport)) {
    Write-Warning "No end-to-end report ($e2eReport). Run target\debug\examples\e2e.exe --release before publishing."
} else {
    $e2eText = [IO.File]::ReadAllText($e2eReport)
    $e2eAge = (Get-Date) - (Get-Item $e2eReport).LastWriteTime
    if ($e2eText -notmatch 'Build under test: \*\*release\*\*') {
        Write-Warning "The end-to-end report is not from the release build. Run target\debug\examples\e2e.exe --release before publishing."
    } elseif ($e2eText -notmatch '\*\*Result: 0 failure\(s\)\.\*\*') {
        Write-Warning "The last end-to-end run did not pass ($e2eReport). Fix it before publishing."
    } else {
        Write-Host ("End-to-end report: release build, 0 failures, written {0:N0} h ago. Make sure it tested this commit." -f $e2eAge.TotalHours)
    }
}
Write-Host "Grif version: $current -> $next ($today)" -ForegroundColor Cyan

if ($DryRun) {
    Write-Host "[DryRun] Would update Cargo.toml, Cargo.lock and CHANGELOG.md."
    if ($Commit) { Write-Host "[DryRun] Would commit: chore: release v$next" }
    if ($Tag) { Write-Host "[DryRun] Would tag: v$next" }
    exit 0
}

# 1. Update Cargo.toml
$updatedToml = $tomlText.Substring(0, $verMatch.Groups[2].Index) + $next + $tomlText.Substring($verMatch.Groups[2].Index + $verMatch.Groups[2].Length)
[IO.File]::WriteAllText($cargoToml, $updatedToml, [Text.UTF8Encoding]::new($false))

# 2. Sync Cargo.lock without hitting the network
& cargo metadata --format-version 1 --manifest-path $cargoToml --offline > $null
if ($LASTEXITCODE -ne 0) {
    & cargo metadata --format-version 1 --manifest-path $cargoToml > $null
    if ($LASTEXITCODE -ne 0) { throw "cargo metadata failed while syncing Cargo.lock" }
}

# 3. Update CHANGELOG.md (promote [Unreleased] -> [X.Y.Z] - YYYY-MM-DD)
if (Test-Path $changelog) {
    $clText = [IO.File]::ReadAllText($changelog)
    $nl = if ($clText.Contains("`r`n")) { "`r`n" } else { "`n" }
    $marker = "## [Unreleased]"
    if ($clText.Contains($marker)) {
        $replacement = "## [Unreleased]$nl$nl## [$next] - $today"
        $idx = $clText.IndexOf($marker)
        $clText = $clText.Substring(0, $idx) + $replacement + $clText.Substring($idx + $marker.Length)
        [IO.File]::WriteAllText($changelog, $clText, [Text.UTF8Encoding]::new($false))
    } else {
        Write-Warning "CHANGELOG.md has no '## [Unreleased]' heading; left unchanged."
    }
}

Write-Host "Updated Cargo.toml, Cargo.lock and CHANGELOG.md to $next." -ForegroundColor Green

if ($Tag -and -not $Commit) {
    $Commit = $true
}

if ($Commit) {
    $files = @('Cargo.toml', 'Cargo.lock')
    if (Test-Path $changelog) { $files += 'CHANGELOG.md' }
    & git -C $root add -- @files
    if ($LASTEXITCODE -ne 0) { throw "git add failed" }
    & git -C $root commit -m "chore: release v$next"
    if ($LASTEXITCODE -ne 0) { throw "git commit failed" }
}

if ($Tag) {
    & git -C $root tag -a "v$next" -m "Release v$next"
    if ($LASTEXITCODE -ne 0) { throw "git tag failed" }
    Write-Host "Created git tag v$next." -ForegroundColor Green
}
