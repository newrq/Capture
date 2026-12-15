# Builds a throwaway library for manual checks: generated clips and screenshots in
# %TEMP%\kuroclip-test\media and separate settings in %TEMP%\kuroclip-test\data.
# Run from the repository root:  powershell -ExecutionPolicy Bypass -File tools\make-test-library.ps1

$ErrorActionPreference = 'Stop'
$ffmpeg = Join-Path $PSScriptRoot '..\third_party\ffmpeg\bin\ffmpeg.exe'
if (-not (Test-Path $ffmpeg)) { throw "FFmpeg not found: $ffmpeg (see docs/PLAN.md, section 2)" }

$root = Join-Path $env:TEMP 'kuroclip-test'
$media = Join-Path $root 'media'
$shots = Join-Path $media 'Screenshots'
if (Test-Path $root) { Remove-Item -Recurse -Force $root }
New-Item -ItemType Directory -Force $shots, (Join-Path $media '.buffer'), (Join-Path $root 'data\config') | Out-Null

function Make([string]$name, [string[]]$arguments) {
    & $ffmpeg -hide_banner -loglevel error -y @arguments (Join-Path $media $name)
    if ($LASTEXITCODE -ne 0) { Write-Warning "skipped $name (encoder not available)" }
}

Make 'Ace on B.mp4' @('-f', 'lavfi', '-i', 'testsrc2=size=1920x1080:rate=30:duration=12', '-c:v', 'libopenh264')
Make 'Clutch 1v3.mp4' @('-f', 'lavfi', '-i', 'mandelbrot=size=1280x720:rate=30', '-t', '8', '-c:v', 'hevc_nvenc')
Make 'Final lap.mkv' @('-f', 'lavfi', '-i', 'life=size=640x360:rate=30:mold=10:ratio=0.5', '-t', '6', '-c:v', 'libsvtav1')
Make 'Physics bug.mp4' @('-f', 'lavfi', '-i', 'smptehdbars=size=1280x720:rate=30', '-t', '75', '-c:v', 'mpeg4', '-q:v', '6')
Make 'Night raid.mp4' @('-f', 'lavfi', '-i', 'gradients=size=1920x1080:rate=30:duration=20:c0=0xd98a4e:c1=0x2f6f8f', '-c:v', 'libopenh264')
Make 'Screenshots\Sunset.png' @('-f', 'lavfi', '-i', 'gradients=size=2560x1440:c0=0xc04ad8:c1=0x3a2a9e', '-frames:v', '1')
Make 'Screenshots\New skin.jpg' @('-f', 'lavfi', '-i', 'testsrc=size=1920x1080', '-frames:v', '1')
Make '.buffer\segment.mp4' @('-f', 'lavfi', '-i', 'testsrc=size=320x240', '-t', '1', '-c:v', 'mpeg4')
Set-Content -Path (Join-Path $media 'broken.mp4') -Value 'not a video' -NoNewline

$m = $media -replace '\\', '/'
$config = @"
[storage]
clips_dir = '$m'
screenshots_dir = '$m/Screenshots'
buffer_dir = '$m/.buffer'
discord_dir = '$m/Discord'
"@
# UTF-8 without BOM: Windows PowerShell 5.1 would add one with Set-Content.
[System.IO.File]::WriteAllText((Join-Path $root 'data\config\config.toml'), $config, (New-Object System.Text.UTF8Encoding $false))

Write-Host "Test library: $media"
Write-Host "Start the app with:"
Write-Host "  cargo run -p app -- --data-dir=$root\data"
