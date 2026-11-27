# package-installer.ps1 - Build Windows per-user Installer via Inno Setup (P8-03)
param(
    [string]$Version = "4.2.0"
)

$ErrorActionPreference = "Stop"
$projectRoot = Split-Path -Parent $PSScriptRoot
Set-Location $projectRoot

function Build-WindowsInstaller {
    param([string]$Ver = "4.2.0")

    $distDir = Join-Path $projectRoot "dist"
    New-Item -ItemType Directory -Force -Path $distDir | Out-Null
    $issFile = Join-Path $projectRoot "packaging\installer.iss"
    $statusPath = Join-Path $distDir "installer_status.json"
    $portableZip = Join-Path $distDir "MolNova-portable.zip"
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)

    if (-not (Test-Path $issFile)) {
        throw "Missing Inno Setup specification: $issFile"
    }

    # Ensure portable fallback archive exists
    if (-not (Test-Path $portableZip)) {
        & "$PSScriptRoot\package-portable.ps1" -Version $Ver
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }

    # Search for real Inno Setup 6 compiler (ISCC.exe)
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
        if (-not (Test-Path $installerExe)) {
            throw "Expected installer output not found: $installerExe"
        }
        $instHash = (Get-FileHash -Path $installerExe -Algorithm SHA256).Hash.ToLower()
        $instBytes = (Get-Item $installerExe).Length
        Add-Content -Path (Join-Path $distDir "SHA256SUMS.txt") -Value "$instHash  MolNova-$Ver-windows-x64-Setup.exe"
        $statusObj = [ordered]@{
            status = "BUILT"
            version = $Ver
            compiler = $iscc
            installer_path = "dist/MolNova-$Ver-windows-x64-Setup.exe"
            installer_bytes = [int64]$instBytes
            installer_sha256 = $instHash
            portable_fallback = "dist/MolNova-portable.zip"
            signed = $false
        }
        [System.IO.File]::WriteAllText($statusPath, (($statusObj | ConvertTo-Json -Depth 4) + "`n"), $utf8NoBom)
        Write-Host "Installer generated: $installerExe ($instBytes bytes)" -ForegroundColor Green
    } else {
        # Honest BLOCKED_TOOL handling: NEVER fabricate a fake Setup.exe by copying molnova.exe
        Get-ChildItem -Path $distDir -Filter "MolNova-*-Setup.exe" -ErrorAction SilentlyContinue | Remove-Item -Force
        Write-Host "BLOCKED_TOOL: Inno Setup 6 (ISCC.exe) is not installed on this host." -ForegroundColor Yellow
        Write-Host "Install Inno Setup 6 via: winget install JRSoftware.InnoSetup" -ForegroundColor Cyan
        Write-Host "Portable fallback remains available at: $portableZip" -ForegroundColor Green
        $statusObj = [ordered]@{
            status = "BLOCKED_TOOL"
            version = $Ver
            missing_tool = "Inno Setup 6 (ISCC.exe)"
            install_command = "winget install JRSoftware.InnoSetup"
            iss_spec = "packaging/installer.iss"
            portable_fallback = "dist/MolNova-portable.zip"
            clean_vm_install_upgrade_uninstall = "BLOCKED_EXTERNAL"
            signed = $false
            note = "No fake Setup.exe fabricated; compile installer.iss with real ISCC.exe and verify on a clean Windows VM."
        }
        [System.IO.File]::WriteAllText($statusPath, (($statusObj | ConvertTo-Json -Depth 4) + "`n"), $utf8NoBom)
    }
}

Build-WindowsInstaller -Ver $Version
exit 0
