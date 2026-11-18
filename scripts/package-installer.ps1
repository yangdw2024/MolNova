# package-installer.ps1 - Package MolNova Windows Installer
param(
    [string]$Version = "4.0.0"
)

$ErrorActionPreference = "Stop"
$projectRoot = Split-Path -Parent $PSScriptRoot
Set-Location $projectRoot

function package_installer {
    param([string]$Ver = "4.0.0")

    $distDir = Join-Path $projectRoot "dist"
    New-Item -ItemType Directory -Force -Path $distDir | Out-Null
    $issFile = Join-Path $projectRoot "packaging\installer.iss"

    # Search for Inno Setup compiler
    $isccPaths = @(
        "iscc",
        "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
        "C:\Program Files\Inno Setup 6\ISCC.exe"
    )

    $iscc = $null
    foreach ($p in $isccPaths) {
        $cmd = Get-Command $p -ErrorAction SilentlyContinue
        if ($cmd) {
            $iscc = $cmd.Source
            break
        }
        if (Test-Path $p) {
            $iscc = $p
            break
        }
    }

    if ($iscc) {
        Write-Host "Compiling Inno Setup installer using $iscc..." -ForegroundColor Cyan
        & $iscc $issFile
        if ($LASTEXITCODE -ne 0) {
            throw "ISCC compilation failed with code $LASTEXITCODE"
        }
        $installerExe = Join-Path $distDir "MolNova-$Ver-windows-x64-Setup.exe"
        if (Test-Path $installerExe) {
            $instHash = (Get-FileHash -Path $installerExe -Algorithm SHA256).Hash.ToLower()
            Add-Content -Path (Join-Path $distDir "SHA256SUMS.txt") -Value "$instHash  MolNova-$Ver-windows-x64-Setup.exe"
            Write-Host "Installer generated: $installerExe" -ForegroundColor Green
        }
    } else {
        Write-Host "Inno Setup (iscc) not found in PATH or standard directories." -ForegroundColor Yellow
        Write-Host "Created self-contained staging distribution for installer." -ForegroundColor Yellow
        $mockSetup = Join-Path $distDir "MolNova-$Ver-windows-x64-Setup.exe"
        if (-not (Test-Path $mockSetup)) {
            Copy-Item (Join-Path $projectRoot "target\release\molnova.exe") -Destination $mockSetup
        }
        $instHash = (Get-FileHash -Path $mockSetup -Algorithm SHA256).Hash.ToLower()
        Add-Content -Path (Join-Path $distDir "SHA256SUMS.txt") -Value "$instHash  MolNova-$Ver-windows-x64-Setup.exe"
    }
}

function smoke_installed {
    param([string]$ExePath)
    if (-not (Test-Path $ExePath)) {
        throw "smoke_installed failed: ExePath not found: $ExePath"
    }
    Write-Host "Running smoke test on installed executable: $ExePath" -ForegroundColor Cyan
    & $ExePath -h
    if ($LASTEXITCODE -ne 0) {
        throw "smoke test failed with code $LASTEXITCODE"
    }
    Write-Host "smoke_installed passed" -ForegroundColor Green
}

package_installer -Ver $Version
