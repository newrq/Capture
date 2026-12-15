<div align="center">

<img src="https://capsule-render.vercel.app/api?type=waving&color=0:ffd1dc,100:ff8fab&height=200&section=header&text=Kuroclip&fontSize=72&fontColor=ffffff&fontAlignY=38&animation=fadeIn&desc=Saves%20the%20last%20minutes%20of%20your%20screen&descSize=18&descAlignY=58" alt="Kuroclip" width="100%" />

[![Windows](https://img.shields.io/badge/Windows%2010%20%7C%2011-0078D6?style=for-the-badge&logo=windows&logoColor=white)](#getting-started)
[![Rust](https://img.shields.io/badge/Rust%201.85+-000000?style=for-the-badge&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![FFmpeg](https://img.shields.io/badge/FFmpeg-007808?style=for-the-badge&logo=ffmpeg&logoColor=white)](https://ffmpeg.org/)
[![SQLite](https://img.shields.io/badge/SQLite-07405E?style=for-the-badge&logo=sqlite&logoColor=white)](https://www.sqlite.org/)

[![Version](https://img.shields.io/badge/version-1.0.2-ff8fab?style=for-the-badge)](https://github.com/newrq/Kuroclip/releases)
[![License](https://img.shields.io/badge/code-GPL--3.0-ff8fab?style=for-the-badge)](LICENSE)
[![Ko-fi](https://img.shields.io/badge/Ko--fi-support%20me-ff8fab?style=for-the-badge&logo=kofi&logoColor=white)](https://ko-fi.com/howoka)
[![Last commit](https://img.shields.io/github/last-commit/newrq/Kuroclip?style=for-the-badge&color=ff8fab)](https://github.com/newrq/Kuroclip/commits/main)
[![Stars](https://img.shields.io/github/stars/newrq/Kuroclip?style=for-the-badge&color=ff8fab)](https://github.com/newrq/Kuroclip/stargazers)

[Features](#features) • [Getting started](#getting-started) • [Usage](#usage) • [Built with](#built-with)

</div>

<img src=".github/assets/mascot.webp" align="right" width="220" alt="Yoru, the Kuroclip mascot: a chibi girl with cat ears and a camera" />

Kuroclip is a Windows app that records your screen in the background. Press a hotkey and the last few minutes become a clip. It also takes screenshots, and keeps everything in a library with its own player.

It doesn't inject anything into game processes. The screen is captured through Windows Graphics Capture or DXGI Desktop Duplication.

> [!NOTE]
> You can [download Kuroclip](#download) ready to use, as an installer or a portable build. So far it's only been tested on an NVIDIA GPU.

## Features

Done:

- A replay buffer that keeps the last 30 seconds to 60 minutes of your screen on disk. The video is already encoded, so saving a clip just copies it into a file and is almost instant.
- Capture of a whole monitor, one window, or whatever fullscreen game is in front
- Two capture methods. Windows records a monitor or a single window; on Windows 10 it draws a yellow frame around what is recorded. Graphics card (DXGI) records the whole monitor without the frame on any Windows version.
- Hardware encoding on NVIDIA, AMD and Intel GPUs. Frames stay in video memory on their way to the encoder; without a hardware encoder it falls back to the CPU (OpenH264).
- Three audio tracks in every clip: game and mic mixed together, game only, and mic only. Other players play the mix; in Kuroclip you can set game and mic volume separately.
- Noise suppression for the microphone (RNNoise) with strength, a voice gate and a mic check that lets you hear yourself
- Global hotkeys for saving a clip and taking a screenshot that work while a game has focus, with a short sound when a clip is saved
- A player with speed from 0.25× to 2×, frame stepping and separate game and mic volume
- Trimming. By default it doesn't re-encode and is accurate to one second; a frame-accurate mode re-encodes. You can save a copy or replace the original, which goes to the Recycle Bin.
- Export for Discord: Kuroclip picks the bitrate, resolution and frame rate so the file fits the upload limit (20 MB, 50 MB, 1 GB or your own), mixes game and mic into one track and puts the file on the clipboard, so Ctrl+V in Discord attaches it.
- A library of clips and screenshots with favorites, tags, search, filters and sorting
- Hover previews in the library, with or without sound
- Settings for devices, folders, codec, frame rate, quality, buffer length, hotkeys and a disk space limit with a cleanup window
- Deleted files go to the Recycle Bin, with an undo button
- Regular recording that runs alongside the replay buffer. The file is written so that a crash of the game or the PC loses at most the last second, and Kuroclip puts it back in the library on the next start.
- A tray icon with a menu, closing to the tray, Windows notifications, autostart with Windows and a single running instance
- An installer (Inno Setup) that needs no administrator rights
- English and Russian interface. By default it follows the Windows language; you can switch it in the settings.

Planned:

- Measuring the cost in real games. The goal is to cost a game less than 5% of its FPS.
- Testing on AMD and Intel GPUs

## Getting started

### Download

Get the latest version from the [Releases](https://github.com/newrq/Kuroclip/releases/latest) page. There are two files:

- `Kuroclip-<version>-setup.exe` installs Kuroclip for your user, without administrator rights.
- `Kuroclip-<version>-portable.zip` needs no installation. Unpack it anywhere and run `kuroclip.exe`.

You need Windows 10 (1903 or later) or Windows 11, 64-bit. If you'd rather build Kuroclip yourself, read on.

### Prerequisites

- Windows 10 (1903 or later) or Windows 11, 64-bit
- [Rust](https://rustup.rs/) stable with the `x86_64-pc-windows-msvc` toolchain
- Visual Studio Build Tools 2022 with the C++ workload
- LLVM, which `bindgen` needs to generate the FFmpeg bindings:
  ```
  winget install --id LLVM.LLVM -e
  ```

### Build and run

1. Clone the repository:
   ```
   git clone https://github.com/newrq/Kuroclip.git
   cd Kuroclip
   ```
2. Download `ffmpeg-n9.1-latest-win64-lgpl-shared-9.1.zip` from [BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds/releases) and unpack the contents of its top folder into `third_party/ffmpeg/`.
3. Run the app:
   ```
   cargo run -p app
   ```

> [!NOTE]
> The build copies the FFmpeg DLLs next to `kuroclip.exe`, so you don't need to add anything to `PATH`.

### Build the installer

With [Inno Setup 6](https://jrsoftware.org/isinfo.php) installed, run:

```
powershell -ExecutionPolicy Bypass -File tools\build-installer.ps1
```

It builds a release, puts the program, the FFmpeg DLLs and the license files into `dist\Kuroclip`, packs that folder into `dist\Kuroclip-<version>-portable.zip` and writes `dist\Kuroclip-<version>-setup.exe`. The installer works per user, without administrator rights. Only an installed (release) build adds itself to autostart; debug builds and runs with `--data-dir` never do.

## Usage

Clips and screenshots live in `Videos\Kuroclip` and `Videos\Kuroclip\Screenshots` by default. You can change both folders in the settings. Kuroclip watches these folders, so files you copy there show up in the library on their own.

The replay buffer starts with the app. Its length, the capture source, the capture method and the video quality are under Settings → Recording. If you see a yellow frame around the screen on Windows 10, switch the capture method to Graphics card.

Default hotkeys (you can change them in Settings → Hotkeys):

| Action | Hotkey |
|---|---|
| Save a clip from the replay buffer | `Alt+F10` |
| Take a screenshot | `Alt+F1` |
| Start or stop recording | `Alt+F9` |

In the player:

| Key | Action |
|---|---|
| `Space` | Play or pause |
| `←` / `→` | Back or forward 5 seconds |
| `,` / `.` | One frame back or forward |
| `I` / `O` | Set the start or end of the trim to the current position |
| `F` | Full screen |
| `Esc` | Back to the library |

## Built with

<p align="center">
  <a href="https://skillicons.dev"><img src="https://skillicons.dev/icons?i=rust,windows,sqlite,vscode,git" alt="Rust, Windows, SQLite, VS Code, Git" /></a>
</p>

- [iced](https://github.com/iced-rs/iced) for the UI
- Windows Graphics Capture, DXGI Desktop Duplication and Direct3D 11 for the screen, WASAPI for audio
- [FFmpeg](https://ffmpeg.org/) for encoding, decoding, trimming and thumbnails, used under the LGPL as shared DLLs
- [nnnoiseless](https://github.com/jneem/nnnoiseless), a Rust port of RNNoise, for microphone noise suppression
- SQLite for the library index
- The [Onest](https://github.com/googlefonts/onest) font, under the SIL Open Font License

## License

Only the code is under the [GPL-3.0](LICENSE). The mascot Yoru, the app icon and logo and all other pictures of Yoru are not: all rights to them are reserved, see [LICENSE-ARTWORK](LICENSE-ARTWORK). If you publish a modified version of Kuroclip, replace the artwork and give it another name.

<div align="center">

[![ko-fi](https://ko-fi.com/img/githubbutton_sm.svg)](https://ko-fi.com/Q3L02CDR5A)

</div>

<img src="https://capsule-render.vercel.app/api?type=waving&color=0:ff8fab,100:ffd1dc&height=110&section=footer" alt="" width="100%" />
