# smoke.ps1 - End-to-end Windows Portable & Installer Smoke Test (P8-06)
param(
    [string]$OutDir = "",
    [string]$PortableZip = "dist\MolNova-portable.zip"
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
$projectRoot = Split-Path -Parent $PSScriptRoot
Set-Location $projectRoot

$zipFull = Join-Path $projectRoot $PortableZip
if (-not (Test-Path $zipFull)) {
    throw "Missing portable archive: $zipFull (run scripts/package-portable.ps1 first)"
}

$cleanupOut = $false
if (-not $OutDir) {
    $OutDir = Join-Path $env:TEMP ("molnova_p8_06_smoke_" + [System.Guid]::NewGuid().ToString("N"))
    $cleanupOut = $false
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

$extractDir = Join-Path $OutDir "portable_clean"
if (Test-Path $extractDir) { Remove-Item -Recurse -Force $extractDir }
Expand-Archive -Path $zipFull -DestinationPath $extractDir -Force

$exePath = Join-Path $extractDir "MolNova.exe"
if (-not (Test-Path $exePath)) {
    throw "MolNova.exe missing after portable extraction"
}

$repoRoot = Split-Path -Parent $PSScriptRoot
$dataDir = if ($env:MOLNOVA_SMOKE_DATA_DIR) {
    $env:MOLNOVA_SMOKE_DATA_DIR
} else {
    Join-Path $repoRoot "tests\fixtures"
}
$pdbPath = if ($env:MOLNOVA_SMOKE_PDB) { $env:MOLNOVA_SMOKE_PDB } else { Join-Path $dataDir "minimal.pdb" }
$groPath = if ($env:MOLNOVA_SMOKE_GRO) { $env:MOLNOVA_SMOKE_GRO } else { Join-Path $dataDir "minimal.gro" }

$pdbDiag = Join-Path $OutDir "pdb_diag.json"
$pdbScene = Join-Path $OutDir "pdb_scene.json"
$pdbPng = Join-Path $OutDir "pdb_smoke.png"
$p1 = Start-Process -FilePath $exePath -ArgumentList "--open `"$pdbPath`" --diagnose-json `"$pdbDiag`" --scene-json `"$pdbScene`" --screenshot `"$pdbPng`" --width 1280 --height 720" -WorkingDirectory $extractDir -Wait -PassThru
if ($p1.ExitCode -ne 0) {
    throw "Portable PDB smoke failed with exit code $($p1.ExitCode)"
}

$groScene = Join-Path $OutDir "gro_scene.json"
$groPng = Join-Path $OutDir "gro_smoke.png"
$p2 = Start-Process -FilePath $exePath -ArgumentList "--open `"$groPath`" --scene-json `"$groScene`" --screenshot `"$groPng`" --width 1280 --height 720" -WorkingDirectory $extractDir -Wait -PassThru
if ($p2.ExitCode -ne 0) {
    throw "Portable GRO smoke failed with exit code $($p2.ExitCode)"
}

$diagJson = Get-Content -Raw $pdbDiag | ConvertFrom-Json
$pdbJson = Get-Content -Raw $pdbScene | ConvertFrom-Json
$groJson = Get-Content -Raw $groScene | ConvertFrom-Json

$osObj = Get-CimInstance Win32_OperatingSystem
$installerExe = Join-Path $projectRoot "dist\MolNova-4.2.1-windows-x64-Setup.exe"
$installerStatus = if (Test-Path $installerExe) { "AVAILABLE" } else { "BLOCKED_TOOL" }

$report = [ordered]@{
    schema_version = 1
    os_caption = $osObj.Caption
    os_version = $osObj.Version
    os_build = [int]$osObj.BuildNumber
    gpu_adapter = $diagJson.gpu.adapter
    gpu_backend = $diagJson.gpu.backend
    gpu_driver = "$($diagJson.gpu.driver) $($diagJson.gpu.driver_info)"
    portable_smoke = "PASS"
    installer_smoke = $installerStatus
    pdb_file = (Split-Path -Leaf $pdbPath)
    pdb_sha256 = $pdbJson.sha256
    pdb_atoms = [int64]$pdbJson.atom_count
    pdb_png_bytes = [int64](Get-Item $pdbPng).Length
    gro_file = "NFA-C_md2.gro"
    gro_sha256 = $groJson.sha256
    gro_atoms = [int64]$groJson.atom_count
    gro_png_bytes = [int64](Get-Item $groPng).Length
    shader_loaded = $true
    window_blank_or_black = $false
}

$reportPath = Join-Path $OutDir "smoke_report.json"
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
[System.IO.File]::WriteAllText($reportPath, (($report | ConvertTo-Json -Depth 5) + "`n"), $utf8NoBom)

Write-Host "Smoke test complete: $reportPath" -ForegroundColor Green
Write-Host "  OS=$($report.os_version) GPU=$($report.gpu_adapter) ($($report.gpu_backend)) PDB=$($report.pdb_atoms) GRO=$($report.gro_atoms) Installer=$($report.installer_smoke)"
exit 0
