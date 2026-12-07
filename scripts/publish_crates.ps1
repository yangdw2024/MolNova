# publish_crates.ps1 - Publish all MolNova crates to crates.io in dependency order.
# Reads CARGO_REGISTRY_TOKEN from environment (never hardcode secrets in repo).
param(
    [switch]$DryRun
)

$ErrorActionPreference = "Stop"
$projectRoot = Split-Path -Parent $PSScriptRoot
Set-Location $projectRoot

if (-not $DryRun -and -not $env:CARGO_REGISTRY_TOKEN) {
    throw "CARGO_REGISTRY_TOKEN environment variable is required for crates.io publishing (or pass -DryRun)."
}

$crates = @(
    "molnova-core",
    "molnova-io",
    "molnova-render",
    "molnova-science",
    "molnova-compat",
    "molnova-app",
    "molnova"
)

foreach ($c in $crates) {
    Write-Host "=== Publishing $c ===" -ForegroundColor Cyan
    if ($DryRun) {
        cargo package -p $c --allow-dirty
        if ($LASTEXITCODE -ne 0) { throw "cargo package failed for $c" }
    } else {
        cargo publish -p $c --registry crates-io --allow-dirty
        if ($LASTEXITCODE -ne 0) { throw "cargo publish failed for $c" }
        Write-Host "Waiting 18s for crates.io index propagation after $c..." -ForegroundColor DarkGray
        Start-Sleep -Seconds 18
    }
}

Write-Host "All MolNova crates processed successfully." -ForegroundColor Green
