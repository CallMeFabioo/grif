<#
.SYNOPSIS
  Starts a built Blood grif.exe, waits for its Settings window and closes it again.

.DESCRIPTION
  A build can succeed and still give a program whose windows never open. This catches that. Grif runs
  with settings of its own in a temporary folder, a shortcut nobody uses and no update check, so an
  installed Grif and its settings are left alone. Nothing is recorded.

.EXAMPLE
  .\scripts\smoke-test.ps1 -Exe dist\build\grif.exe
#>
param([Parameter(Mandatory)][string]$Exe, [int]$TimeoutSeconds = 60)

$ErrorActionPreference = 'Stop'
$Exe = (Resolve-Path -LiteralPath $Exe).Path
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;
namespace Grif {
    public static class SmokeWindows {
        delegate bool Each(IntPtr window, IntPtr data);
        [DllImport("user32")] static extern bool EnumWindows(Each each, IntPtr data);
        [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
        [DllImport("user32")] static extern bool IsWindowVisible(IntPtr window);
        [DllImport("user32", CharSet = CharSet.Unicode)] static extern int GetWindowTextW(IntPtr window, StringBuilder text, int size);
        public static bool Shown(int process, string title) {
            bool found = false;
            EnumWindows((window, data) => {
                uint owner; GetWindowThreadProcessId(window, out owner);
                var text = new StringBuilder(200); GetWindowTextW(window, text, 200);
                if (owner == process && IsWindowVisible(window) && text.ToString() == title) found = true;
                return !found;
            }, IntPtr.Zero);
            return found;
        }
    }
}
'@

$folder = Join-Path ([IO.Path]::GetTempPath()) "grif-smoke-$([guid]::NewGuid().ToString('N'))"
New-Item -ItemType Directory -Force (Join-Path $folder 'gifs') | Out-Null
$config = Join-Path $folder 'config.json'
@{ shortcut = 'ctrl+alt+shift+super+f22'; output_dir = (Join-Path $folder 'gifs'); check_for_updates = $false } |
    ConvertTo-Json | Set-Content -LiteralPath $config
$log = Join-Path $folder 'log.txt'
$before = $env:GRIF_CONFIG
$env:GRIF_CONFIG = $config
$app = $null
try {
    $app = Start-Process -FilePath $Exe -ArgumentList '--settings' -PassThru -RedirectStandardError $log
    $null = $app.Handle # Keeps the exit code readable.
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while (-not [Grif.SmokeWindows]::Shown($app.Id, "Grif $([char]0x2014) Settings")) {
        if ($app.HasExited) { throw "grif.exe ended with code $($app.ExitCode) before showing Settings" }
        if ($clock.Elapsed.TotalSeconds -gt $TimeoutSeconds) { throw "Settings did not open in $TimeoutSeconds seconds" }
        Start-Sleep -Milliseconds 100
    }
    Write-Host "Settings opened after $($clock.ElapsedMilliseconds) ms"
    Start-Sleep -Seconds 1
    if ($app.HasExited) { throw "grif.exe ended with code $($app.ExitCode) after showing Settings" }
    $quit = Start-Process -FilePath $Exe -ArgumentList 'grif://quit' -PassThru
    if (-not $quit.WaitForExit(15000)) { $quit.Kill(); throw 'the quit request did not end' }
    if (-not $app.WaitForExit(15000)) { throw 'grif.exe did not quit' }
    if ($app.ExitCode -ne 0) { throw "grif.exe quit with code $($app.ExitCode)" }
    Write-Host 'Grif quit cleanly'
} finally {
    if ($app -and -not $app.HasExited) { $app.Kill(); $app.WaitForExit() }
    if (Test-Path $log) { Get-Content $log | ForEach-Object { Write-Host "    $_" } }
    $env:GRIF_CONFIG = $before
    Remove-Item -Recurse -Force -LiteralPath $folder -ErrorAction SilentlyContinue
}
