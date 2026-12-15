# Builds a release of Kuroclip and its installer.
#   powershell -ExecutionPolicy Bypass -File tools\build-installer.ps1
# Result: dist\Kuroclip (the files), dist\Kuroclip-<version>-portable.zip and
# dist\Kuroclip-<version>-setup.exe (needs Inno Setup 6).
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
Write-Host "Kuroclip $version"

cargo build --release -p app
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }

$ffmpeg = Join-Path $root 'third_party\ffmpeg'
if (-not (Test-Path (Join-Path $ffmpeg 'bin\avcodec-*.dll'))) {
    throw 'FFmpeg DLLs not found in third_party\ffmpeg\bin (see README, "Building")'
}

$stage = Join-Path $root 'dist\Kuroclip'
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force (Join-Path $stage 'licenses') | Out-Null

Copy-Item 'target\release\kuroclip.exe' $stage
# The icon build.rs drew, for the setup program itself (not installed).
$icon = Get-ChildItem 'target\release\build' -Recurse -Filter 'kuroclip.ico' |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
if (-not $icon) { throw 'kuroclip.ico not found under target\release\build' }
Copy-Item $icon.FullName $stage
# Only the libraries the app loads; ffmpeg.exe and friends are not shipped.
Get-ChildItem (Join-Path $ffmpeg 'bin') -Filter '*.dll' | Copy-Item -Destination $stage

$licenses = Join-Path $stage 'licenses'
Copy-Item 'LICENSE' (Join-Path $licenses 'LICENSE-Kuroclip.txt')
Copy-Item 'LICENSE-ARTWORK' (Join-Path $licenses 'LICENSE-Kuroclip-artwork.txt')
Copy-Item (Join-Path $ffmpeg 'LICENSE.txt') (Join-Path $licenses 'LICENSE-FFmpeg.txt')
Copy-Item 'crates\app\assets\fonts\OFL.txt' (Join-Path $licenses 'LICENSE-Onest-font.txt')
Copy-Item 'installer\THIRD-PARTY.txt' $licenses

# The portable build: the same files in a zip, inside a Kuroclip folder.
$zip = Join-Path $root "dist\Kuroclip-$version-portable.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path $stage -DestinationPath $zip -CompressionLevel Optimal
Write-Host "Portable: dist\Kuroclip-$version-portable.zip"

$iscc = @(
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
    "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
) | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) {
    Write-Warning 'Inno Setup 6 not found: files are staged in dist\Kuroclip, the installer was not built.'
    Write-Warning 'Install it with: winget install --id JRSoftware.InnoSetup -e'
    exit 0
}
$numeric = ($version -split '[-+]')[0]
& $iscc "/DAppVersion=$version" "/DAppNumericVersion=$numeric" "/DStageDir=$stage" 'installer\kuroclip.iss'
if ($LASTEXITCODE -ne 0) { throw 'ISCC failed' }
Write-Host "Installer: dist\Kuroclip-$version-setup.exe"
