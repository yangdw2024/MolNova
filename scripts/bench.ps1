# bench.ps1 - Run benchmarks
$ErrorActionPreference = "Stop"
$projectRoot = Split-Path -Parent $PSScriptRoot

$env:PATH = "D:\cargo\bin;" + $env:PATH
$env:RUSTUP_HOME = "D:\rustup"
$env:CARGO_HOME = "D:\cargo"

Set-Location $projectRoot

Write-Host "Running MolNova benchmarks..." -ForegroundColor Yellow
cargo run --release -p molnova-bench
if ($LASTEXITCODE -ne 0) {
    Write-Host "Benchmark FAILED" -ForegroundColor Red
    exit 1
}
Write-Host "Benchmark complete" -ForegroundColor Green
