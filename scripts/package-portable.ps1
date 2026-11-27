# package-portable.ps1 - Package MolNova portable archive & manifest (P8-02)
param(
    [string]$Version = "4.2.0"
)

$ErrorActionPreference = "Stop"
$projectRoot = Split-Path -Parent $PSScriptRoot
Set-Location $projectRoot

function Build-PortablePackage {
    param([string]$Ver = "4.2.0")

    $distDir = Join-Path $projectRoot "dist"
    $stageDir = Join-Path $distDir "portable\MolNova-portable"
    $zipPath = Join-Path $distDir "MolNova-portable.zip"
    $manifestPath = Join-Path $projectRoot "packaging\portable_manifest.json"

    Write-Host "Cleaning staging directory & caches: $stageDir" -ForegroundColor Cyan
    if (Test-Path $stageDir) { Remove-Item -Recurse -Force $stageDir }
    New-Item -ItemType Directory -Force -Path (Join-Path $stageDir "resources\i18n") | Out-Null

    $molnovaExe = Join-Path $projectRoot "target\release\molnova.exe"
    if (-not (Test-Path $molnovaExe)) {
        throw "Missing $molnovaExe - please run scripts/build-release.ps1 first"
    }

    # Copy ONLY clean release executable + resources + LICENSE + README
    Copy-Item -Force $molnovaExe -Destination (Join-Path $stageDir "MolNova.exe")
    Copy-Item -Force (Join-Path $projectRoot "packaging\molnova.exe.manifest") -Destination (Join-Path $stageDir "MolNova.exe.manifest")
    Copy-Item -Force (Join-Path $projectRoot "assets\app_icon.ico") -Destination (Join-Path $stageDir "resources\app_icon.ico")
    Copy-Item -Force (Join-Path $projectRoot "assets\i18n\zh-CN.json") -Destination (Join-Path $stageDir "resources\i18n\zh-CN.json")
    Copy-Item -Force (Join-Path $projectRoot "assets\i18n\en-US.json") -Destination (Join-Path $stageDir "resources\i18n\en-US.json")

    $rootLicense = Join-Path $projectRoot "LICENSE"
    if (Test-Path $rootLicense) {
        Copy-Item -Force $rootLicense -Destination (Join-Path $stageDir "LICENSE")
    } else {
        $mitText = @"
MIT License

Copyright (c) 2026 MolNova Team

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.
"@
        [System.IO.File]::WriteAllText((Join-Path $stageDir "LICENSE"), $mitText, (New-Object System.Text.UTF8Encoding($false)))
    }

    $unsignedZh = "$([char]0x672A)$([char]0x7B7E)$([char]0x540D)"
    $portableReadme = @(
        "# MolNova v$Ver Portable (Windows x64)"
        ""
        "- Launch: Extract to any folder (Unicode/spaces supported) and double-click MolNova.exe. No admin rights, no Python/Conda."
        "- Signing Status ($unsignedZh / Unsigned): This portable archive is an unsigned native build. Verify SHA256SUMS.txt before execution; never bypass OS security warnings."
        "- User Data: Preferences and cache are stored under %APPDATA%\MolNova or %LOCALAPPDATA%\MolNova."
        "- CLI Diagnostics: MolNova.exe --diagnose-json diag.json --open sample.pdb --screenshot scene.png"
    ) -join "`n"
    [System.IO.File]::WriteAllText((Join-Path $stageDir "README.md"), ($portableReadme + "`n"), (New-Object System.Text.UTF8Encoding($false)))

    # Strict cleanliness audit before archiving: reject Python/conda/cache/personal/font files
    $forbiddenPatterns = @("*.py", "*.pyc", "*conda*", "*.mproj", "*.mnov", "*.log", "*.tmp", "*.ttf", "*.ttc", "*.otf")
    $allStaged = Get-ChildItem -Path $stageDir -Recurse -File
    foreach ($f in $allStaged) {
        foreach ($pat in $forbiddenPatterns) {
            if ($f.Name -like $pat) {
                throw "Forbidden file found in portable staging: $($f.FullName) (matched $pat)"
            }
        }
    }

    # Build file inventory + internal SHA256SUMS.txt
    $entries = @()
    $sumLines = New-Object System.Collections.Generic.List[string]
    $sortedFiles = $allStaged | Sort-Object FullName
    $stageRootLen = $stageDir.TrimEnd('\').Length + 1
    foreach ($f in $sortedFiles) {
        $rel = $f.FullName.Substring($stageRootLen).Replace('\', '/')
        $hash = (Get-FileHash -Path $f.FullName -Algorithm SHA256).Hash.ToLower()
        $entries += [ordered]@{
            path = $rel
            bytes = [int64]$f.Length
            sha256 = $hash
        }
        $sumLines.Add("$hash  $rel")
    }

    $sumsInStage = Join-Path $stageDir "SHA256SUMS.txt"
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($sumsInStage, (($sumLines -join "`n") + "`n"), $utf8NoBom)

    # Also record SHA256SUMS.txt itself in manifest so zip contents match manifest 1:1
    $sumsFileObj = Get-Item $sumsInStage
    $sumsHash = (Get-FileHash -Path $sumsInStage -Algorithm SHA256).Hash.ToLower()
    $entries += [ordered]@{
        path = "SHA256SUMS.txt"
        bytes = [int64]$sumsFileObj.Length
        sha256 = $sumsHash
    }

    # Compress to dist/MolNova-portable.zip
    if (Test-Path $zipPath) { Remove-Item -Force $zipPath }
    Write-Host "Compressing to $zipPath ..." -ForegroundColor Cyan
    Compress-Archive -Path "$stageDir\*" -DestinationPath $zipPath -Force

    $zipObj = Get-Item $zipPath
    $zipHash = (Get-FileHash -Path $zipPath -Algorithm SHA256).Hash.ToLower()
    $exeObj = Get-Item (Join-Path $stageDir "MolNova.exe")
    $exeHash = (Get-FileHash -Path $exeObj.FullName -Algorithm SHA256).Hash.ToLower()

    # Write dist/SHA256SUMS.txt
    $distSums = "$exeHash  MolNova.exe`n$zipHash  MolNova-portable.zip`n"
    [System.IO.File]::WriteAllText((Join-Path $distDir "SHA256SUMS.txt"), $distSums, $utf8NoBom)

    # Write packaging/portable_manifest.json
    $manifestObj = [ordered]@{
        schema_version = 1
        product = "MolNova v$Ver"
        version = $Ver
        archive = "dist/MolNova-portable.zip"
        archive_bytes = [int64]$zipObj.Length
        archive_sha256 = $zipHash
        signed = $false
        signing_notice = "$unsignedZh (Unsigned binary); verify SHA256SUMS.txt before execution."
        contains_python_or_conda = $false
        files = $entries
    }
    $manifestJson = ($manifestObj | ConvertTo-Json -Depth 5) + "`n"
    [System.IO.File]::WriteAllText($manifestPath, $manifestJson, $utf8NoBom)

    Write-Host "Portable package created: $zipPath ($($zipObj.Length) bytes, SHA256=$zipHash)" -ForegroundColor Green
    Write-Host "Manifest updated: $manifestPath ($($entries.Count) files)" -ForegroundColor Green
}

Build-PortablePackage -Ver $Version
exit 0
