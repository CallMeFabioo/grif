<#
.SYNOPSIS
  Bumps Grif's strict SemVer version in package.blood, src\version.blood and CHANGELOG.md.

.DESCRIPTION
  Reads the version from package.blood and updates it to the next patch, minor, major, or an
  explicit MAJOR.MINOR.PATCH version, there and in src\version.blood, which the app shows. Moves
  the [Unreleased] section in CHANGELOG.md under the new version heading with today's date.

  The desktop tests are the release gate (docs/testing.md, "Test matrix"). This script does not run
  them, since they take over the mouse and keyboard.

.PARAMETER Target
  One of: patch, minor, major, or an explicit strict SemVer version (e.g. 0.2.0).

.PARAMETER DryRun
  Print what would change without writing any files or running git commands.

.PARAMETER Commit
  Stage the changed files and create a release commit (chore: release vX.Y.Z).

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
# Every file that names the version, and where.
$versionFiles = [ordered]@{
    'package.blood'     = '(?m)(^\s*version:\s*")([^"]+)(")'
    'src\version.blood' = '(GRIF_VERSION: str = ")([^"]+)(")'
}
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

$found = @{}
foreach ($file in $versionFiles.Keys) {
    $text = [IO.File]::ReadAllText((Join-Path $root $file))
    $match = [regex]::Match($text, $versionFiles[$file])
    if (-not $match.Success) { throw "Could not find the version in $file" }
    $found[$file] = @{ Text = $text; Group = $match.Groups[2] }
}
$current = $found['package.blood'].Group.Value
foreach ($file in $found.Keys) {
    if ($found[$file].Group.Value -ne $current) { throw "$file says $($found[$file].Group.Value), package.blood says $current; make them agree first." }
}
$curParts = Parse-StrictSemVer $current
if (-not $curParts) {
    throw "Current version '$current' in package.blood is not strict SemVer (MAJOR.MINOR.PATCH)."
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

Write-Host "Before publishing, run the desktop tests with --input against the packaged program (docs\testing.md)."
Write-Host "Grif version: $current -> $next ($today)" -ForegroundColor Cyan

if ($DryRun) {
    Write-Host "[DryRun] Would update $($versionFiles.Keys -join ', ') and CHANGELOG.md."
    if ($Commit) { Write-Host "[DryRun] Would commit: chore: release v$next" }
    if ($Tag) { Write-Host "[DryRun] Would tag: v$next" }
    exit 0
}

# 1. The version itself
foreach ($file in $found.Keys) {
    $group = $found[$file].Group
    $text = $found[$file].Text.Remove($group.Index, $group.Length).Insert($group.Index, $next)
    [IO.File]::WriteAllText((Join-Path $root $file), $text, [Text.UTF8Encoding]::new($false))
}

# 2. Update CHANGELOG.md (promote [Unreleased] -> [X.Y.Z] - YYYY-MM-DD)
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

Write-Host "Updated $($versionFiles.Keys -join ', ') and CHANGELOG.md to $next." -ForegroundColor Green

if ($Tag -and -not $Commit) {
    $Commit = $true
}

if ($Commit) {
    $files = @($versionFiles.Keys)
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
