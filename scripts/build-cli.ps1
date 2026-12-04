# Builds the `lt` CLI/MCP binary and places it where Tauri bundles sidecars.
# Runs automatically as Tauri's beforeBuildCommand / beforeDevCommand.
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
if (-not $env:VULKAN_SDK) { . (Join-Path $root "build-env.ps1") | Out-Null }

$cfg = if ($args -contains "--dev") { "debug" } else { "release" }

Push-Location $root
try {
    if ($cfg -eq "release") { cargo build -p lt-cli --release } else { cargo build -p lt-cli }
    if ($LASTEXITCODE -ne 0) { throw "cargo build -p lt-cli failed" }
    $target = (cargo metadata --format-version 1 --no-deps | ConvertFrom-Json).target_directory
    $dest = Join-Path $root "src-tauri\binaries\lt-x86_64-pc-windows-msvc.exe"
    New-Item -ItemType Directory -Force (Split-Path $dest) | Out-Null
    Copy-Item (Join-Path $target "$cfg\lt.exe") $dest -Force
    Write-Host "lt.exe ($cfg) -> $dest"
} finally {
    Pop-Location
}
