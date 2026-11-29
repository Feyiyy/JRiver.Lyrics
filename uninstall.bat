@echo off
cd /d "%~dp0"
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0uninstall.ps1"
if errorlevel 1 (
    echo Uninstall failed with code %errorlevel%.
    pause
    exit /b %errorlevel%
)
echo Done.
pause
