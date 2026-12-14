@echo off
setlocal
echo Testing the Dexter window. Keep it visible.
start "" /wait "%~dp0Dexter.exe" --self-test
set "code=%errorlevel%"
if "%code%"=="0" (echo PASS - Dexter window checks completed.) else (echo FAILED - Exit code %code%.)
pause
exit /b %code%
