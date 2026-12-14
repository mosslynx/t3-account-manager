@echo off
setlocal
python -X utf8 "%~dp0..\tools\static_routes.py" ensure
if errorlevel 1 (
    echo Check Clash on port 7897 and the local bridge on ports 18082 and 18083.
    pause
    exit /b 1
)
echo Both static exits verified.
if /I not "%~1"=="--quiet" pause
