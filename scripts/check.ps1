# check.ps1 - MolNova 质量检查统一入口
# Usage: .\scripts\check.ps1 -Level quick|full

param(
    [Parameter(Mandatory=$false)]
    [ValidateSet("quick", "full")]
    [string]$Level = "quick"
)

$ErrorActionPreference = "Stop"
$projectRoot = Split-Path -Parent $PSScriptRoot

# Set Rust environment only if not already provided by caller
if (-not $env:RUSTUP_HOME) { $env:RUSTUP_HOME = "D:\rustup" }
if (-not $env:CARGO_HOME) { $env:CARGO_HOME = "D:\cargo" }
$cargoBin = Join-Path $env:CARGO_HOME "bin"
if ((Test-Path $cargoBin) -and ($env:PATH -notlike "*$cargoBin*")) {
    $env:PATH = "$cargoBin;" + $env:PATH
}

Set-Location $projectRoot

$failed = @()

function Run-Step {
    param([string]$Name, [scriptblock]$Script)
    Write-Host "`n=== $Name ===" -ForegroundColor Cyan
    & $Script
    if ($LASTEXITCODE -ne 0) {
        Write-Host "FAILED: $Name (exit $LASTEXITCODE)" -ForegroundColor Red
        $script:failed += $Name
    } else {
        Write-Host "OK: $Name" -ForegroundColor Green
    }
}

Write-Host "MolNova quality check - Level: $Level" -ForegroundColor Yellow

# Quick level: fmt + clippy
Run-Step "cargo fmt --check" {
    cargo fmt --all -- --check
}

Run-Step "cargo clippy" {
    cargo clippy --workspace --all-targets -- -D warnings
}

# Full level: also test + build + mnbench diagnostics
if ($Level -eq "full") {
    Run-Step "cargo test" {
        cargo test --workspace
    }

    Run-Step "cargo build" {
        cargo build --workspace
    }

    Run-Step "mnbench inspect diagnostics" {
        cargo run -p molnova-bench --bin mnbench -- inspect --help
    }

    Run-Step "mnbench render diagnostics" {
        cargo run -p molnova-bench --bin mnbench -- render --help
    }
}

# Summary
Write-Host "`n========== Summary ==========" -ForegroundColor Yellow
if ($failed.Count -eq 0) {
    Write-Host "ALL CHECKS PASSED" -ForegroundColor Green
    exit 0
} else {
    Write-Host "FAILED STEPS: $($failed -join ', ')" -ForegroundColor Red
    exit 1
}
