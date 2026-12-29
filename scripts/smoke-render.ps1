# Smoke Render Automation Script (F2-08)
# Builds and executes molnova.exe headless offscreen render for real PDB and GRO fixtures.

param(
    [string]$OutputDir = "target/smoke-render",
    [string]$DataDir = ""
)

$ErrorActionPreference = "Stop"

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$repoDir = (Resolve-Path (Join-Path $scriptDir "..")).Path
Set-Location $repoDir

if (-not $DataDir) {
    $DataDir = Join-Path $scriptDir "..\..\..\v5_blueprint\MolNova_完整核验_全产品无人值守重建包_20261029\90_原始进度快照_只读\04_测试数据"
}

$realPdb = if ($env:MOLNOVA_SMOKE_PDB) { $env:MOLNOVA_SMOKE_PDB } else { Join-Path $DataDir "PM6-NFA-C.pdb" }
$realGro = Join-Path $DataDir "NFA-C_md2.gro"

if (-not (Test-Path $realPdb)) {
    Write-Error "Real PDB file not found: $realPdb"
    exit 1
}
if (-not (Test-Path $realGro)) {
    Write-Error "Real GRO file not found: $realGro"
    exit 1
}

Write-Host "=== 1. Building molnova CLI binary ===" -ForegroundColor Cyan
cargo build -p molnova-app --bin molnova
if ($LASTEXITCODE -ne 0) {
    Write-Error "Failed to build molnova binary"
    exit 1
}

$binPath = "target\debug\molnova.exe"
if (-not (Test-Path $binPath)) {
    Write-Error "Binary not found at $binPath"
    exit 1
}

if (-not (Test-Path $OutputDir)) {
    New-Item -ItemType Directory -Path $OutputDir -Force | Out-Null
}

# --- PDB Smoke Run ---
Write-Host "=== 2. Running Smoke Render on real PDB (321k atoms) ===" -ForegroundColor Cyan
$pdbPng = Join-Path $OutputDir "pdb_scene.png"
$pdbSceneJson = Join-Path $OutputDir "pdb_scene.json"
$pdbDiagJson = Join-Path $OutputDir "pdb_diag.json"

& $binPath --open $realPdb --screenshot $pdbPng --scene-json $pdbSceneJson --diagnose-json $pdbDiagJson --width 1024 --height 768
if ($LASTEXITCODE -ne 0) {
    Write-Error "molnova execution failed on PDB"
    exit 1
}

if (-not (Test-Path $pdbPng)) {
    Write-Error "PDB PNG screenshot was not generated: $pdbPng"
    exit 1
}
$pdbPngSize = (Get-Item $pdbPng).Length
if ($pdbPngSize -lt 10000) {
    Write-Error "PDB PNG is suspiciously small ($pdbPngSize bytes), likely blank"
    exit 1
}

$pdbScene = Get-Content $pdbSceneJson -Raw | ConvertFrom-Json
if ($pdbScene.atom_count -ne 321554) {
    Write-Error "PDB atom count mismatch: expected 321554, got $($pdbScene.atom_count)"
    exit 1
}
Write-Host "  PDB verified: $($pdbScene.atom_count) atoms, PNG size: $pdbPngSize bytes" -ForegroundColor Green

# --- GRO Smoke Run ---
Write-Host "=== 3. Running Smoke Render on real GRO (69k atoms) ===" -ForegroundColor Cyan
$groPng = Join-Path $OutputDir "gro_scene.png"
$groSceneJson = Join-Path $OutputDir "gro_scene.json"
$groDiagJson = Join-Path $OutputDir "gro_diag.json"

& $binPath --open $realGro --screenshot $groPng --scene-json $groSceneJson --diagnose-json $groDiagJson --width 1024 --height 768
if ($LASTEXITCODE -ne 0) {
    Write-Error "molnova execution failed on GRO"
    exit 1
}

if (-not (Test-Path $groPng)) {
    Write-Error "GRO PNG screenshot was not generated: $groPng"
    exit 1
}
$groPngSize = (Get-Item $groPng).Length
if ($groPngSize -lt 10000) {
    Write-Error "GRO PNG is suspiciously small ($groPngSize bytes), likely blank"
    exit 1
}

$groScene = Get-Content $groSceneJson -Raw | ConvertFrom-Json
if ($groScene.atom_count -ne 69110) {
    Write-Error "GRO atom count mismatch: expected 69110, got $($groScene.atom_count)"
    exit 1
}
Write-Host "  GRO verified: $($groScene.atom_count) atoms, PNG size: $groPngSize bytes" -ForegroundColor Green

Write-Host "=== Smoke Render Automation PASSED ===" -ForegroundColor Green
exit 0
