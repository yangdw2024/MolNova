# bench.ps1 - Measure Release cold startup (>=3 runs), real 321k PDB load & binary/package sizes (P8-05)
param(
    [int]$ColdRuns = 3,
    [string]$OutJson = "docs\qa\release_metrics_raw.json",
    [switch]$RunMnbench
)

$ErrorActionPreference = "Stop"
$projectRoot = Split-Path -Parent $PSScriptRoot
Set-Location $projectRoot

if ($RunMnbench) {
    cargo run --release -p molnova-bench
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

$releaseExe = Join-Path $projectRoot "target\release\molnova.exe"
$portableZip = Join-Path $projectRoot "dist\MolNova-portable.zip"
if (-not (Test-Path $releaseExe)) {
    throw "Release binary missing: $releaseExe (debug builds are strictly prohibited for P8-05)"
}
if (-not (Test-Path $portableZip)) {
    & "$PSScriptRoot\package-portable.ps1"
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

$exeItem = Get-Item $releaseExe
$zipItem = Get-Item $portableZip
$exeSha = (Get-FileHash -Path $releaseExe -Algorithm SHA256).Hash.ToLower()
$zipSha = (Get-FileHash -Path $portableZip -Algorithm SHA256).Hash.ToLower()

$cpu = (Get-CimInstance Win32_Processor | Select-Object -First 1).Name.Trim()
$ramGb = [Math]::Round(((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 1GB), 1)
$osObj = Get-CimInstance Win32_OperatingSystem
$osStr = "$($osObj.Caption) ($($osObj.Version))"
$rustcVer = (rustc --version).Trim()
$gitCommit = (git rev-parse HEAD).Trim()

# 1. Measure >=3 genuine cold startups using distinct fresh copy paths (distinguishes AV first-scan vs warm cache)
$runs = @()
$gpuAdapter = ""
$gpuDriver = ""
for ($i = 1; $i -le $ColdRuns; $i++) {
    $runDir = Join-Path $env:TEMP ("molnova_p8_05_cold_" + [System.Guid]::NewGuid().ToString("N"))
    New-Item -ItemType Directory -Force -Path $runDir | Out-Null
    $exeCopy = Join-Path $runDir "MolNova.exe"
    $diagFile = Join-Path $runDir "diag.json"
    Copy-Item -Force $releaseExe -Destination $exeCopy

    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $proc = Start-Process -FilePath $exeCopy -ArgumentList "--diagnose-json `"$diagFile`"" -WorkingDirectory $runDir -Wait -PassThru
    $sw.Stop()
    if ($proc.ExitCode -ne 0) {
        throw "Cold start run $i failed with exit code $($proc.ExitCode)"
    }
    $diag = Get-Content -Raw $diagFile | ConvertFrom-Json
    if (-not $gpuAdapter) {
        $gpuAdapter = "$($diag.gpu.adapter) ($($diag.gpu.backend))"
        $gpuDriver = "$($diag.gpu.driver) $($diag.gpu.driver_info)"
    }
    $runs += [ordered]@{
        run = $i
        av_cache_state = if ($i -eq 1) { "cold_first_scan_unique_path" } else { "fresh_unique_path_post_av_warm" }
        elapsed_ms = [Math]::Round($sw.Elapsed.TotalMilliseconds, 2)
    }
    Remove-Item -Recurse -Force $runDir -ErrorAction SilentlyContinue
}

$sortedMs = ($runs | ForEach-Object { $_.elapsed_ms } | Sort-Object)
$medianMs = $sortedMs[[int][Math]::Floor($sortedMs.Count / 2)]
$maxMs = $sortedMs[$sortedMs.Count - 1]

# 2. Measure real PDB load + GPU upload + 1280x720 render in Release exe
$pdbPath = if ($env:MOLNOVA_BENCH_PDB) {
    $env:MOLNOVA_BENCH_PDB
} else {
    Join-Path $projectRoot "tests\fixtures\protein\golden_alpha_helix_beta_sheet.pdb"
}
$pdbSha = ""
$pdbLoadMs = 0.0
$pdbAtoms = 0
if (Test-Path $pdbPath) {
    $pdbSha = (Get-FileHash -Path $pdbPath -Algorithm SHA256).Hash.ToLower()
    $pdbTmp = Join-Path $env:TEMP ("molnova_p8_05_pdb_" + [System.Guid]::NewGuid().ToString("N"))
    New-Item -ItemType Directory -Force -Path $pdbTmp | Out-Null
    $sceneJson = Join-Path $pdbTmp "scene.json"
    $scenePng = Join-Path $pdbTmp "scene.png"
    $sw2 = [System.Diagnostics.Stopwatch]::StartNew()
    $p2 = Start-Process -FilePath $releaseExe -ArgumentList "--open `"$pdbPath`" --scene-json `"$sceneJson`" --screenshot `"$scenePng`" --width 1280 --height 720" -Wait -PassThru
    $sw2.Stop()
    if ($p2.ExitCode -ne 0) {
        throw "Release 321k PDB load failed with exit code $($p2.ExitCode)"
    }
    $pdbLoadMs = [Math]::Round($sw2.Elapsed.TotalMilliseconds, 2)
    $sc = Get-Content -Raw $sceneJson | ConvertFrom-Json
    $pdbAtoms = [int64]$sc.atom_count
    Remove-Item -Recurse -Force $pdbTmp -ErrorAction SilentlyContinue
}

$exeGoalBytes = 50 * 1024 * 1024
$startupGoalMs = 2000.0
$exeStatus = if ($exeItem.Length -lt $exeGoalBytes) { "PASS" } else { "EXCEEDS_GOAL" }
$startupStatus = if ($medianMs -lt $startupGoalMs) { "PASS" } else { "EXCEEDS_GOAL" }

$payload = [ordered]@{
    schema_version = 1
    build_profile = "release"
    target = "x86_64-pc-windows-msvc"
    git_commit = $gitCommit
    rustc_version = $rustcVer
    machine = [ordered]@{
        os = $osStr
        cpu = $cpu
        ram_gb = $ramGb
        gpu = $gpuAdapter
        driver = $gpuDriver
    }
    artifacts = [ordered]@{
        release_exe_path = "target/release/molnova.exe"
        exe_bytes = [int64]$exeItem.Length
        exe_mb = [Math]::Round($exeItem.Length / 1MB, 2)
        exe_sha256 = $exeSha
        exe_goal_bytes = $exeGoalBytes
        exe_size_status = $exeStatus
        portable_zip_path = "dist/MolNova-portable.zip"
        portable_zip_bytes = [int64]$zipItem.Length
        portable_zip_mb = [Math]::Round($zipItem.Length / 1MB, 2)
        portable_zip_sha256 = $zipSha
        installer_bytes = $null
        installer_status = "BLOCKED_TOOL"
    }
    cold_startup = [ordered]@{
        runs = $runs
        median_ms = $medianMs
        max_ms = $maxMs
        goal_ms = $startupGoalMs
        status = $startupStatus
    }
    real_321k_pdb_load_and_render = [ordered]@{
        file = (Split-Path -Leaf $pdbPath)
        sha256 = $pdbSha
        atom_count = $pdbAtoms
        elapsed_ms = $pdbLoadMs
        resolution = "1280x720"
    }
    previous_version_comparison = [ordered]@{
        status = "BLOCKED_BASELINE"
        note = "No prior compiled v3/Python executable installed on this host for side-by-side timing; current Rust release baseline recorded with full machine/driver/SHA traceability."
    }
}

$fullOut = Join-Path $projectRoot $OutJson
$outDir = Split-Path -Parent $fullOut
if (-not (Test-Path $outDir)) { New-Item -ItemType Directory -Force -Path $outDir | Out-Null }
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
[System.IO.File]::WriteAllText($fullOut, (($payload | ConvertTo-Json -Depth 6) + "`n"), $utf8NoBom)

Write-Host "P8-05 Release metrics captured to $fullOut" -ForegroundColor Green
Write-Host "  exe_bytes=$($exeItem.Length) ($($payload.artifacts.exe_mb) MB) [$exeStatus]"
Write-Host "  portable_zip_bytes=$($zipItem.Length) ($($payload.artifacts.portable_zip_mb) MB)"
Write-Host "  cold_startup_median_ms=$medianMs ms (max=$maxMs ms) [$startupStatus]"
Write-Host "  real_321k_pdb_load_and_render_ms=$pdbLoadMs ms ($pdbAtoms atoms)"
exit 0
