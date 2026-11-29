@echo off
title CodeMgr dev

rem Change to the directory of this script
cd /d "%~dp0"

rem Make sure cargo/rustup is on PATH (default rustup install location)
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"

rem If a previous dev instance is still running, offer to kill it first,
rem otherwise Vite will fail with "Found another Vite dev process".
tasklist /FI "IMAGENAME eq codemgr.exe" 2>nul | findstr /I "codemgr.exe" >nul
if not errorlevel 1 (
    echo An existing CodeMgr dev instance is still running.
    choice /C YN /M "Kill it and start a fresh one"
    if errorlevel 2 exit /b 0
    taskkill /F /IM codemgr.exe >nul 2>nul
    for /f "tokens=5" %%a in ('netstat -ano ^| findstr /R ":1420[^0-9]"') do taskkill /F /PID %%a >nul 2>nul
    timeout /t 2 /nobreak >nul 2>nul
)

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
