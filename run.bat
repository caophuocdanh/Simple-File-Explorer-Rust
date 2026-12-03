@echo off
cls
TITLE File Explorer Server
ECHO Khoi dong File Explorer server (doc cau hinh tu config.toml)...

if exist "%~dp0simple-file-explorer.exe" (
    "%~dp0simple-file-explorer.exe" %*
) else if exist "%~dp0release\server\simple-file-explorer.exe" (
    "%~dp0release\server\simple-file-explorer.exe" %*
) else if exist "%~dp0target\release\simple-file-explorer.exe" (
    "%~dp0target\release\simple-file-explorer.exe" %*
) else (
    cargo run --release --bin simple-file-explorer -- %*
)

ECHO Server da dung lai.
pause
