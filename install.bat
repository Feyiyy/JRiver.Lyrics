@echo off
cd /d "%~dp0"
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0install.ps1"
if errorlevel 1 (
    echo Install failed with code %errorlevel%.
    pause
    exit /b %errorlevel%
)
echo Done.
pause
