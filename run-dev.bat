@echo off
title CodeMgr dev

rem Change to the directory of this script
cd /d "%~dp0"

rem Make sure cargo/rustup is on PATH (default rustup install location)
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"

rem Inspect local TCP listeners only. Never take ownership of another process.
powershell.exe -NoLogo -NoProfile -NonInteractive -Command "try { $listeners = [System.Net.NetworkInformation.IPGlobalProperties]::GetIPGlobalProperties().GetActiveTcpListeners(); if ($listeners.Port -contains 1420) { Write-Host '[ERROR] Dev port 1420 is already in use. Nothing was stopped.'; exit 1 }; exit 0 } catch { Write-Error $_; exit 1 }"
if errorlevel 1 exit /b 1

where pnpm >nul 2>nul
if errorlevel 1 (
    echo [ERROR] pnpm not found. Please install Node.js and pnpm first.
    pause
    exit /b 1
)

echo Starting CodeMgr in dev mode (close this window or press Ctrl+C to stop)...
call pnpm tauri dev

echo.
echo dev process exited.
pause
