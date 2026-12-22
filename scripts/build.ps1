$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    Write-Host "Building ytmusic-background (release)..." -ForegroundColor Cyan
    cargo build --release -p ytmusic-daemon
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Write-Host "Building YTM Desktop UI (release)..." -ForegroundColor Cyan
    Set-Location (Join-Path $root "apps\ui")
    bun run build
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    bun run tauri build
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Write-Host "Done! Binaries ready in target\release\." -ForegroundColor Green
} finally {
    Pop-Location
}
