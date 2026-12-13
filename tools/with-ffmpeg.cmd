@echo off
rem Cargo runner: puts the FFmpeg DLLs on PATH for cargo run and cargo test.
set "PATH=%~dp0..\third_party\ffmpeg\bin;%PATH%"
%*
