# package-portable.ps1 - Package MolNova portable archive
param(
    [string]$Version = "4.0.0"
)

$ErrorActionPreference = "Stop"
$projectRoot = Split-Path -Parent $PSScriptRoot
Set-Location $projectRoot

function package_portable {
    param([string]$Ver = "4.0.0")

    $distDir = Join-Path $projectRoot "dist"
    $stageName = "MolNova-v$Ver-windows-x64"
    $stageDir = Join-Path $distDir "portable\$stageName"
    $zipPath = Join-Path $distDir "MolNova-v$Ver-windows-x64-portable.zip"

    Write-Host "Creating portable package directory: $stageDir" -ForegroundColor Cyan
    if (Test-Path $stageDir) { Remove-Item -Recurse -Force $stageDir }
    New-Item -ItemType Directory -Force -Path $stageDir | Out-Null

    $releaseDir = Join-Path $projectRoot "target\release"
    $molnovaExe = Join-Path $releaseDir "molnova.exe"
    $mnbenchExe = Join-Path $releaseDir "mnbench.exe"

    if (-not (Test-Path $molnovaExe)) {
        throw "Missing $molnovaExe - please run build-release.ps1 first"
    }

    Copy-Item $molnovaExe -Destination $stageDir
    if (Test-Path $mnbenchExe) {
        Copy-Item $mnbenchExe -Destination $stageDir
    }

    # Create README in portable bundle
    $bundleReadme = Join-Path $stageDir "README.txt"
    "MolNova Molecular Visualization System v$Ver`r`nRun molnova.exe to start GUI." | Out-File -FilePath $bundleReadme -Encoding utf8

    Write-Host "Compressing to $zipPath ..." -ForegroundColor Cyan
    if (Test-Path $zipPath) { Remove-Item -Force $zipPath }
    Compress-Archive -Path "$stageDir\*" -DestinationPath $zipPath -Force

    # Compute SHA256 checksums
    $sumsFile = Join-Path $distDir "SHA256SUMS.txt"
    $zipHash = (Get-FileHash -Path $zipPath -Algorithm SHA256).Hash.ToLower()
    $exeHash = (Get-FileHash -Path $molnovaExe -Algorithm SHA256).Hash.ToLower()

    $manifest = "$exeHash  molnova.exe`r`n$zipHash  MolNova-v$Ver-windows-x64-portable.zip`r`n"
    Set-Content -Path $sumsFile -Value $manifest -Encoding ascii

    Write-Host "Portable package created: $zipPath" -ForegroundColor Green
    Write-Host "SHA256: $zipHash" -ForegroundColor Green
}

package_portable -Ver $Version
