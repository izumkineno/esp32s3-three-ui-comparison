<#
.SYNOPSIS
    Build and flash one of the three ESP32-S3 dashboard firmwares
    (mirui, Slint, or embedded-graphics UI).

.DESCRIPTION
    All targets share the board, sampler and dashboard content; only the UI
    backend differs (targets/esp32s3 = mirui, targets/esp32s3-slint = Slint,
    targets/esp32s3-eg = embedded-graphics). This script builds the selected
    target and flashes it over USB (default COM3, 16 MB flash); the board
    boots the new firmware right away.

.EXAMPLE
    .\scripts\flash-switch.ps1 mirui
    .\scripts\flash-switch.ps1 slint
    .\scripts\flash-switch.ps1 eg
    .\scripts\flash-switch.ps1 slint -Port COM4 -SkipBuild

.NOTES
    Prerequisites: esp cargo toolchain and espflash on PATH; each target's
    .cargo/config.toml selects xtensa-esp32s3-none-elf. Close any serial
    monitor holding the port first (e.g. .omc/scripts/readport.ps1).
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true, Position = 0)]
    [ValidateSet('mirui', 'slint', 'eg', 'embedded-graphics')]
    [string]$Target,
    [string]$Port = 'COM3',
    [switch]$SkipBuild
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot

switch ($Target) {
    'mirui' { $dir = 'targets/esp32s3';       $elf = 'wsesp32-esp32s3' }
    'slint' { $dir = 'targets/esp32s3-slint'; $elf = 'wsesp32-esp32s3-slint' }
    'eg' { $dir = 'targets/esp32s3-eg'; $elf = 'wsesp32-esp32s3-eg' }
    'embedded-graphics' { $dir = 'targets/esp32s3-eg'; $elf = 'wsesp32-esp32s3-eg' }
}

if (-not $SkipBuild) {
    Write-Host "Building $Target ..."
    Push-Location (Join-Path $root $dir)
    try {
        cargo build --release
        if ($LASTEXITCODE -ne 0) { throw "cargo build failed for $Target (exit $LASTEXITCODE)" }
    }
    finally {
        Pop-Location
    }
}

$bin = Join-Path $root "target/xtensa-esp32s3-none-elf/release/$elf"
if (-not (Test-Path $bin)) { throw "firmware not found: $bin (build first, or drop -SkipBuild)" }

Write-Host "Flashing $Target ($elf) -> $Port ..."
& espflash flash -p $Port --flash-size 16mb --flash-mode dio --flash-freq 80mhz $bin
if ($LASTEXITCODE -ne 0) { throw "espflash failed for $Target (exit $LASTEXITCODE)" }

Write-Host "Done: $Target firmware flashed (board rebooted into it)."
