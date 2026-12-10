@echo off
setlocal
cd /d "%~dp0"

set "EXE=%~dp0target\release\aimtrainer.exe"

if not exist "%EXE%" (
    echo aimtrainer is not built yet.
    echo Building the release build now - this can take a few minutes on first run...
    echo.
    cargo build --release --workspace
    if errorlevel 1 (
        echo.
        echo Build failed. Press any key to close this window.
        pause >nul
        exit /b 1
    )
)

rem Launch detached so this console window closes immediately.
rem Optional: add default flags before %* (example for an Aimlabs preset):
rem start "" "%EXE%" --game aimlab --sens 0.42 --dpi 800 --scenario motionshot --fov 103 %*
start "" "%EXE%" %*
exit /b 0
