# bench.ps1 - Run benchmarks
$ErrorActionPreference = "Stop"
$projectRoot = Split-Path -Parent $PSScriptRoot

if (-not $env:RUSTUP_HOME) { $env:RUSTUP_HOME = "D:\rustup" }
if (-not $env:CARGO_HOME) { $env:CARGO_HOME = "D:\cargo" }
$cargoBin = Join-Path $env:CARGO_HOME "bin"
if ((Test-Path $cargoBin) -and ($env:PATH -notlike "*$cargoBin*")) {
    $env:PATH = "$cargoBin;" + $env:PATH
}

Set-Location $projectRoot

Write-Host "Running MolNova benchmarks..." -ForegroundColor Yellow
cargo run --release -p molnova-bench
if ($LASTEXITCODE -ne 0) {
    Write-Host "Benchmark FAILED" -ForegroundColor Red
    exit 1
}
Write-Host "Benchmark complete" -ForegroundColor Green
