# build-release.ps1 - Build MolNova release binaries and packages
$ErrorActionPreference = "Stop"
$projectRoot = Split-Path -Parent $PSScriptRoot

if (-not $env:RUSTUP_HOME) { $env:RUSTUP_HOME = "D:\rustup" }
if (-not $env:CARGO_HOME) { $env:CARGO_HOME = "D:\cargo" }
$cargoBin = Join-Path $env:CARGO_HOME "bin"
if ((Test-Path $cargoBin) -and ($env:PATH -notlike "*$cargoBin*")) {
    $env:PATH = "$cargoBin;" + $env:PATH
}

Set-Location $projectRoot

Write-Host "Building MolNova release (--locked)..." -ForegroundColor Yellow
cargo build --release --locked --workspace
if ($LASTEXITCODE -ne 0) {
    Write-Host "Build FAILED" -ForegroundColor Red
    exit 1
}

Write-Host "`nBuild output binaries:" -ForegroundColor Cyan
Get-ChildItem -Path "target\release" -Filter "*.exe" | Select-Object Name, @{N='SizeMB';E={[math]::Round($_.Length/1MB,2)}}

# Packaging portable and installer
Write-Host "`nPackaging Portable Archive..." -ForegroundColor Yellow
& "$PSScriptRoot\package-portable.ps1"

Write-Host "`nPackaging Windows Installer..." -ForegroundColor Yellow
& "$PSScriptRoot\package-installer.ps1"

Write-Host "`nRelease build and packaging completed successfully!" -ForegroundColor Green
