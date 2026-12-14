# Builds a release of Capture and its installer.
#   powershell -ExecutionPolicy Bypass -File tools\build-installer.ps1
# Result: dist\Capture (the files) and dist\Capture-<version>-setup.exe (needs Inno Setup 6).
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
Write-Host "Capture $version"

cargo build --release -p app
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }

$ffmpeg = Join-Path $root 'third_party\ffmpeg'
if (-not (Test-Path (Join-Path $ffmpeg 'bin\avcodec-*.dll'))) {
    throw 'FFmpeg DLLs not found in third_party\ffmpeg\bin (see README, "Building")'
}

$stage = Join-Path $root 'dist\Capture'
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force (Join-Path $stage 'licenses') | Out-Null

Copy-Item 'target\release\capture.exe' $stage
# The icon build.rs drew, for the setup program itself (not installed).
$icon = Get-ChildItem 'target\release\build' -Recurse -Filter 'capture.ico' |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
if (-not $icon) { throw 'capture.ico not found under target\release\build' }
Copy-Item $icon.FullName $stage
# Only the libraries the app loads; ffmpeg.exe and friends are not shipped.
Get-ChildItem (Join-Path $ffmpeg 'bin') -Filter '*.dll' | Copy-Item -Destination $stage

$licenses = Join-Path $stage 'licenses'
Copy-Item 'LICENSE' (Join-Path $licenses 'LICENSE-Capture.txt')
Copy-Item (Join-Path $ffmpeg 'LICENSE.txt') (Join-Path $licenses 'LICENSE-FFmpeg.txt')
Copy-Item 'crates\app\assets\fonts\OFL.txt' (Join-Path $licenses 'LICENSE-Onest-font.txt')
Copy-Item 'installer\THIRD-PARTY.txt' $licenses

$iscc = @(
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
    "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
) | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) {
    Write-Warning 'Inno Setup 6 not found: files are staged in dist\Capture, the installer was not built.'
    Write-Warning 'Install it with: winget install --id JRSoftware.InnoSetup -e'
    exit 0
}
$numeric = ($version -split '[-+]')[0]
& $iscc "/DAppVersion=$version" "/DAppNumericVersion=$numeric" "/DStageDir=$stage" 'installer\capture.iss'
if ($LASTEXITCODE -ne 0) { throw 'ISCC failed' }
Write-Host "Installer: dist\Capture-$version-setup.exe"
