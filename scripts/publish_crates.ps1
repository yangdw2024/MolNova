# publish_crates.ps1 - Publish all MolNova crates to crates.io in dependency order.
# Uses an isolated temporary CARGO_HOME to bypass local mirror lag (e.g. tuna)
# and checks crates.io API first so re-runs are idempotent.
# Reads CARGO_REGISTRY_TOKEN from environment (never hardcode secrets in repo).
param(
    [switch]$DryRun,
    [string]$Version = "4.2.1"
)

$ErrorActionPreference = "Stop"
$projectRoot = Split-Path -Parent $PSScriptRoot
Set-Location $projectRoot

if (-not $DryRun -and -not $env:CARGO_REGISTRY_TOKEN) {
    throw "CARGO_REGISTRY_TOKEN environment variable is required for crates.io publishing (or pass -DryRun)."
}

$origCargoHome = $env:CARGO_HOME
$pubCargoHome = Join-Path $projectRoot "target\_cargo_home_pub"
New-Item -ItemType Directory -Force -Path $pubCargoHome | Out-Null

function Test-CratePublished {
    param([string]$Name, [string]$Ver)
    try {
        $resp = Invoke-RestMethod -Uri "https://crates.io/api/v1/crates/$Name/$Ver" -Headers @{ "User-Agent" = "MolNova-Publisher/1.0" } -TimeoutSec 10
        return ($null -ne $resp.version)
    } catch {
        return $false
    }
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

try {
    $env:CARGO_HOME = $pubCargoHome
    foreach ($c in $crates) {
        if (-not $DryRun -and (Test-CratePublished -Name $c -Ver $Version)) {
            Write-Host "=== [SKIP] $c v$Version already on crates.io ===" -ForegroundColor Yellow
            continue
        }
        Write-Host "=== Publishing $c v$Version ===" -ForegroundColor Cyan
        if ($DryRun) {
            cargo package -p $c --allow-dirty
            if ($LASTEXITCODE -ne 0) { throw "cargo package failed for $c" }
        } else {
            cargo publish -p $c --registry crates-io --allow-dirty
            if ($LASTEXITCODE -ne 0) { throw "cargo publish failed for $c" }
            Write-Host "Waiting 15s for crates.io sparse index after $c..." -ForegroundColor DarkGray
            Start-Sleep -Seconds 15
        }
    }
} finally {
    $env:CARGO_HOME = $origCargoHome
}

Write-Host "All MolNova crates processed successfully." -ForegroundColor Green
