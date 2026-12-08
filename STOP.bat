@echo off
setlocal EnableExtensions
title PROJECT X - STOP
cd /d "%~dp0"

echo STOP stops new actions only - it does NOT close open positions.

if exist "data\runtime\projectx.pid" (
  set /p PID=<data\runtime\projectx.pid
  echo Sending stop to PID %PID% ...
  taskkill /PID %PID% /T >nul 2>&1
  del /f /q "data\runtime\projectx.pid" >nul 2>&1
  echo Stopped.
) else (
  echo No PID file. Attempting image name stop...
  taskkill /IM projectx.exe /T >nul 2>&1
  echo Done.
)
pause
exit /b 0
