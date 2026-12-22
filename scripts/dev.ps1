$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    Write-Host "Building ytmusic-background daemon..." -ForegroundColor Cyan
    cargo build -p ytmusic-daemon
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Write-Host "Starting YTM Desktop UI (Tauri dev)..." -ForegroundColor Cyan
    Set-Location (Join-Path $root "apps\ui")
    bun run tauri dev
} finally {
    Pop-Location
}
