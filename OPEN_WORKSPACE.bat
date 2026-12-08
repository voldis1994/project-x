@echo off
setlocal EnableExtensions
title PROJECT X - Capital.com workspace
cd /d "%~dp0"

if not exist "target\release\projectx.exe" (
  echo projectx.exe not found - running INSTALL.bat first...
  call "%~dp0INSTALL.bat"
  if errorlevel 1 (
    pause
    exit /b 1
  )
)

echo Opening agent-owned Capital.com workspace window...
"target\release\projectx.exe" open-workspace
set ERR=%ERRORLEVEL%
echo Done. Exit code %ERR%
pause
exit /b %ERR%
