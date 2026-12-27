<#
.SYNOPSIS
    Builds the self-contained Windows Installer (`dist\SoundCloudDesktop-Setup.exe`)
    bundling `soundcloud-rs.exe`, `xray.exe`, `geoip.dat`, `geosite.dat`, and `Uninstall.exe`.
#>
$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
$installerDir = $PSScriptRoot
$releaseDir = Join-Path $repoRoot "target\release"
$distDir = Join-Path $repoRoot "dist"
$payloadZip = Join-Path $installerDir "payload.zip"

Write-Host "==> 1/4 Building release SoundCloud client..." -ForegroundColor Cyan
Push-Location $repoRoot
try {
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "Main client build failed" }
} finally {
    Pop-Location
}

Write-Host "==> 2/4 Building standalone Uninstall.exe..." -ForegroundColor Cyan
Push-Location $installerDir
try {
    # Ensure placeholder payload.zip exists only if setup bin is parsed by cargo metadata
    if (-not (Test-Path $payloadZip)) {
        [System.IO.File]::WriteAllBytes($payloadZip, [byte[]]@())
    }
    cargo build --release --bin uninstall
    if ($LASTEXITCODE -ne 0) { throw "Uninstaller build failed" }
} finally {
    Pop-Location
}

Write-Host "==> 3/4 Packing compressed payload.zip..." -ForegroundColor Cyan
$stageDir = Join-Path $env:TEMP ("sc_installer_stage_" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $stageDir | Out-Null
try {
    Copy-Item (Join-Path $releaseDir "soundcloud-rs.exe") (Join-Path $stageDir "soundcloud-rs.exe")
    Copy-Item (Join-Path $releaseDir "xray.exe")          (Join-Path $stageDir "xray.exe")
    Copy-Item (Join-Path $releaseDir "geoip.dat")         (Join-Path $stageDir "geoip.dat")
    Copy-Item (Join-Path $releaseDir "geosite.dat")       (Join-Path $stageDir "geosite.dat")
    Copy-Item (Join-Path $installerDir "target\release\uninstall.exe") (Join-Path $stageDir "Uninstall.exe")

    if (Test-Path $payloadZip) { Remove-Item -Force $payloadZip }
    Compress-Archive -Path (Join-Path $stageDir "*") -DestinationPath $payloadZip -CompressionLevel Optimal
} finally {
    Remove-Item -Recurse -Force $stageDir -ErrorAction SilentlyContinue
}

Write-Host "==> 4/4 Building self-contained dist\SoundCloudDesktop-Setup.exe..." -ForegroundColor Cyan
Push-Location $installerDir
try {
    cargo build --release --bin setup
    if ($LASTEXITCODE -ne 0) { throw "Setup build failed" }
} finally {
    Pop-Location
}

New-Item -ItemType Directory -Force -Path $distDir | Out-Null
$outExe = Join-Path $distDir "SoundCloudDesktop-Setup.exe"
Copy-Item -Force (Join-Path $installerDir "target\release\setup.exe") $outExe
Remove-Item -Force (Join-Path $distDir "SoundCloud-Setup.exe") -ErrorAction SilentlyContinue
Remove-Item -Force $payloadZip -ErrorAction SilentlyContinue

$sizeMb = [math]::Round((Get-Item $outExe).Length / 1MB, 2)
Write-Host "SUCCESS: Built $outExe ($sizeMb MB)" -ForegroundColor Green
