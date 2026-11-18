# build-release.ps1 - Build release binary
$ErrorActionPreference = "Stop"
$projectRoot = Split-Path -Parent $PSScriptRoot

$env:PATH = "D:\cargo\bin;" + $env:PATH
$env:RUSTUP_HOME = "D:\rustup"
$env:CARGO_HOME = "D:\cargo"

Set-Location $projectRoot

Write-Host "Building MolNova release..." -ForegroundColor Yellow
cargo build --release --workspace
if ($LASTEXITCODE -ne 0) {
    Write-Host "Build FAILED" -ForegroundColor Red
    exit 1
}

Write-Host "`nBuild output:" -ForegroundColor Cyan
Get-ChildItem -Path "target\release" -Filter "*.exe" | Select-Object Name, @{N='SizeMB';E={[math]::Round($_.Length/1MB,2)}}
Write-Host "`nBuild OK" -ForegroundColor Green
