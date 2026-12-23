<#
.SYNOPSIS
  Gives a built grif.exe its icon, version details and window mode.

.DESCRIPTION
  Blood links every program as a console program with Blood's own version details. This replaces
  the version resource, adds the icon and marks the file as a windowed program, so that starting
  Grif never opens a console. Run it before the file is signed or hashed.

.EXAMPLE
  .\scripts\stamp-exe.ps1 -Exe dist\build\grif.exe -Version 0.6.1
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][ValidatePattern('^\d+\.\d+\.\d+$')][string]$Version,
    # assets\grif.ico by default.
    [string]$Icon
)

$ErrorActionPreference = 'Stop'
$Exe = (Resolve-Path -LiteralPath $Exe).ProviderPath
if (-not $Icon) { $Icon = Join-Path (Split-Path -Parent $PSScriptRoot) 'assets\grif.ico' }
$Icon = (Resolve-Path -LiteralPath $Icon).ProviderPath

if (-not ('Grif.Resources' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
namespace Grif {
    public static class Resources {
        [DllImport("kernel32", SetLastError = true, CharSet = CharSet.Unicode)]
        public static extern IntPtr BeginUpdateResourceW(string file, bool deleteExisting);
        [DllImport("kernel32", SetLastError = true)]
        public static extern bool UpdateResourceW(IntPtr update, IntPtr type, IntPtr name, ushort language, byte[] data, int size);
        [DllImport("kernel32", SetLastError = true)]
        public static extern bool EndUpdateResourceW(IntPtr update, bool discard);
    }
}
'@
}

# The strings of a VERSIONINFO resource: nodes of (length, value length, is text, key, value,
# children), each on a 4-byte boundary.
function New-Node([string]$key, [byte[]]$value, [int]$valueLength, [int]$isText, [byte[][]]$children) {
    $stream = [IO.MemoryStream]::new()
    $writer = [IO.BinaryWriter]::new($stream)
    $pad = { while ($stream.Length % 4 -ne 0) { $writer.Write([byte]0); $writer.Flush() } }
    $writer.Write([uint16]0); $writer.Write([uint16]$valueLength); $writer.Write([uint16]$isText)
    $writer.Write([Text.Encoding]::Unicode.GetBytes($key + "`0")); $writer.Flush()
    & $pad
    if ($value.Length) { $writer.Write($value); $writer.Flush() }
    foreach ($child in $children) { & $pad; $writer.Write($child); $writer.Flush() }
    $bytes = $stream.ToArray()
    [BitConverter]::GetBytes([uint16]$bytes.Length).CopyTo($bytes, 0)
    return , $bytes
}

function New-VersionInfo([string]$version) {
    $n = [int[]]$version.Split('.')
    $fixed = [IO.BinaryWriter]::new([IO.MemoryStream]::new())
    $high = [uint32]($n[0] * 65536 + $n[1]); $low = [uint32]($n[2] * 65536)
    # Signature, structure version, file and product version, flags mask, flags, Windows NT, program.
    foreach ($field in 0xFEEF04BDL, 0x10000, $high, $low, $high, $low, 0x3F, 0, 0x40004, 1, 0, 0, 0) {
        $fixed.Write([uint32]$field)
    }
    $strings = [ordered]@{
        CompanyName      = 'Grif contributors'
        FileDescription  = 'Grif'
        FileVersion      = $version
        InternalName     = 'grif.exe'
        LegalCopyright   = 'Copyright (c) 2026 Grif contributors. MIT License.'
        OriginalFilename = 'grif.exe'
        ProductName      = 'Grif'
        ProductVersion   = $version
        Comments         = 'Record a screen region and turn it into a GIF.'
    }
    $entries = foreach ($key in $strings.Keys) {
        $text = $strings[$key] + "`0"
        , (New-Node $key ([Text.Encoding]::Unicode.GetBytes($text)) $text.Length 1 @())
    }
    $table = New-Node '040904b0' @() 0 1 $entries
    $file = New-Node 'StringFileInfo' @() 0 1 @(, $table)
    $translation = New-Node 'Translation' ([byte[]](0x09, 0x04, 0xB0, 0x04)) 4 0 @()
    $var = New-Node 'VarFileInfo' @() 0 1 @(, $translation)
    return , (New-Node 'VS_VERSION_INFO' $fixed.BaseStream.ToArray() 52 0 @($file, $var))
}

$RT_ICON = 3; $RT_GROUP_ICON = 14; $RT_VERSION = 16; $english = 0x409

$ico = [IO.File]::ReadAllBytes($Icon)
$count = [BitConverter]::ToUInt16($ico, 4)
if ([BitConverter]::ToUInt16($ico, 2) -ne 1 -or $count -eq 0) { throw "$Icon is not an icon" }

$update = [Grif.Resources]::BeginUpdateResourceW($Exe, $false)
if ($update -eq [IntPtr]::Zero) { throw [ComponentModel.Win32Exception]::new() }
$done = $false
try {
    $set = {
        param($type, $id, [byte[]]$data)
        if (-not [Grif.Resources]::UpdateResourceW($update, [IntPtr]$type, [IntPtr]$id, $english, $data, $data.Length)) {
            throw [ComponentModel.Win32Exception]::new()
        }
    }
    # In the file each image is found by its offset, in the program by its resource id.
    $group = [IO.MemoryStream]::new()
    $group.Write($ico, 0, 6)
    for ($i = 0; $i -lt $count; $i++) {
        $entry = 6 + 16 * $i
        $size = [BitConverter]::ToInt32($ico, $entry + 8)
        $offset = [BitConverter]::ToInt32($ico, $entry + 12)
        $image = [byte[]]::new($size)
        [Array]::Copy($ico, $offset, $image, 0, $size)
        & $set $RT_ICON ($i + 1) $image
        $group.Write($ico, $entry, 12)
        $group.Write([BitConverter]::GetBytes([uint16]($i + 1)), 0, 2)
    }
    & $set $RT_GROUP_ICON 1 $group.ToArray()
    & $set $RT_VERSION 1 (New-VersionInfo $Version)
    $done = $true
} finally {
    if (-not [Grif.Resources]::EndUpdateResourceW($update, -not $done) -and $done) {
        throw [ComponentModel.Win32Exception]::new()
    }
}

# The subsystem in the PE header: 3 is console, 2 is windows.
$file = [IO.File]::Open($Exe, 'Open', 'ReadWrite')
try {
    $reader = [IO.BinaryReader]::new($file)
    $file.Position = 0x3C
    $header = $reader.ReadInt32()
    $file.Position = $header
    if ($reader.ReadUInt32() -ne 0x4550) { throw "$Exe is not a Windows program" }
    $file.Position = $header + 0x5C
    $subsystem = $reader.ReadUInt16()
    if ($subsystem -notin 2, 3) { throw "$Exe has the unexpected subsystem $subsystem" }
    $file.Position = $header + 0x5C
    $file.Write([BitConverter]::GetBytes([uint16]2), 0, 2)
} finally {
    $file.Dispose()
}

$printed = (Get-Item -LiteralPath $Exe).VersionInfo
if ($printed.FileVersion -ne $Version -or $printed.ProductName -ne 'Grif') {
    throw "$Exe reports '$($printed.ProductName) $($printed.FileVersion)' after stamping, expected 'Grif $Version'"
}
