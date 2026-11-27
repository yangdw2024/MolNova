# build-release.ps1 - Build MolNova Windows x86_64-pc-windows-msvc binaries & stage resources (P8-01)
param(
    [ValidateSet("release", "debug", "both")]
    [string]$Profile = "release",
    [string]$Target = "x86_64-pc-windows-msvc",
    [switch]$SkipPackaging
)

$ErrorActionPreference = "Stop"
$projectRoot = Split-Path -Parent $PSScriptRoot

if (-not $env:RUSTUP_HOME) { $env:RUSTUP_HOME = "D:\rustup" }
if (-not $env:CARGO_HOME) { $env:CARGO_HOME = "D:\cargo" }
$cargoBin = Join-Path $env:CARGO_HOME "bin"
if ((Test-Path $cargoBin) -and ($env:PATH -notlike "*$cargoBin*")) {
    $env:PATH = "$cargoBin;" + $env:PATH
}

Set-Location $projectRoot

# 1. Auto-detect Microsoft C++ Build Tools (MSVC linker)
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$hasLink = $null -ne (Get-Command link.exe -ErrorAction SilentlyContinue)
$hasVs = (Test-Path $vswhere) -and ((& $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath) -ne $null)
if (-not $hasLink -and -not $hasVs) {
    Write-Host "ERROR: Microsoft C++ Build Tools (MSVC x64 linker) not detected." -ForegroundColor Red
    Write-Host "Install command:" -ForegroundColor Yellow
    Write-Host '  winget install Microsoft.VisualStudio.2022.BuildTools --override "--add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"' -ForegroundColor Cyan
    exit 2
}

function Invoke-CargoBuild {
    param([string]$BuildProfile)
    if ($BuildProfile -eq "release") {
        Write-Host "Building MolNova release (--locked, target $Target)..." -ForegroundColor Yellow
        cargo build --release --locked --workspace
    } else {
        Write-Host "Building MolNova debug (--locked, target $Target)..." -ForegroundColor Yellow
        cargo build --locked --workspace
    }
    if ($LASTEXITCODE -ne 0) {
        Write-Host "Build FAILED ($BuildProfile) with exit code $LASTEXITCODE" -ForegroundColor Red
        exit $LASTEXITCODE
    }
}

if ($Profile -eq "both") {
    Invoke-CargoBuild -BuildProfile "debug"
    Invoke-CargoBuild -BuildProfile "release"
} else {
    Invoke-CargoBuild -BuildProfile $Profile
}

# 2. Stage release executable + external resources (icon, DPI-aware manifest, i18n, LICENSE)
if ($Profile -eq "release" -or $Profile -eq "both") {
    $releaseDir = Join-Path $projectRoot "target\release"
    $molnovaExe = Join-Path $releaseDir "molnova.exe"
    if (-not (Test-Path $molnovaExe)) {
        Write-Host "Missing release binary: $molnovaExe" -ForegroundColor Red
        exit 3
    }

    $stageDir = Join-Path $projectRoot "dist\release-stage"
    if (Test-Path $stageDir) { Remove-Item -Recurse -Force $stageDir }
    New-Item -ItemType Directory -Force -Path (Join-Path $stageDir "resources\i18n") | Out-Null

    Copy-Item -Force $molnovaExe -Destination (Join-Path $stageDir "MolNova.exe")
    Copy-Item -Force (Join-Path $projectRoot "packaging\molnova.exe.manifest") -Destination (Join-Path $stageDir "MolNova.exe.manifest")
    Copy-Item -Force (Join-Path $projectRoot "assets\app_icon.ico") -Destination (Join-Path $stageDir "resources\app_icon.ico")
    Copy-Item -Force (Join-Path $projectRoot "assets\i18n\*.json") -Destination (Join-Path $stageDir "resources\i18n\")
    if (Test-Path (Join-Path $projectRoot "LICENSE")) {
        Copy-Item -Force (Join-Path $projectRoot "LICENSE") -Destination (Join-Path $stageDir "LICENSE")
    }
    if (Test-Path (Join-Path $projectRoot "README.md")) {
        Copy-Item -Force (Join-Path $projectRoot "README.md") -Destination (Join-Path $stageDir "README.md")
    }

    Write-Host "`nBuild output binaries:" -ForegroundColor Cyan
    Get-ChildItem -Path $releaseDir -Filter "*.exe" | Select-Object Name, @{N='SizeBytes';E={$_.Length}}, @{N='SizeMB';E={[math]::Round($_.Length/1MB,2)}}

    if (-not $SkipPackaging) {
        Write-Host "`nPackaging Portable Archive..." -ForegroundColor Yellow
        & "$PSScriptRoot\package-portable.ps1"
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

        if (Test-Path "$PSScriptRoot\package-installer.ps1") {
            Write-Host "`nPackaging Windows Installer..." -ForegroundColor Yellow
            & "$PSScriptRoot\package-installer.ps1"
            if ($LASTEXITCODE -ne 0) {
                Write-Host "Installer step returned code $LASTEXITCODE (portable package remains ready)" -ForegroundColor Yellow
            }
        }
    }
}

Write-Host "`nRelease build completed successfully!" -ForegroundColor Green
exit 0
