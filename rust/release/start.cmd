@echo off
setlocal
if not defined REFACTORED_STATE set "REFACTORED_STATE=%LOCALAPPDATA%\FactorioServerRefactored"
if not defined REFACTORED_PORT set "REFACTORED_PORT=8707"
"%~dp0refactored.exe" dashboard serve "%REFACTORED_STATE%" "%REFACTORED_PORT%" %*
exit /b %errorlevel%
