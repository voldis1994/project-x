@echo off
setlocal EnableExtensions
title PROJECT X - TEST / DIAGNOSTICS
cd /d "%~dp0"

if not exist "target\release\projectx.exe" (
  cargo build --release -p projectx-core
  if errorlevel 1 (
    pause
    exit /b 1
  )
)

echo Running cargo tests...
cargo test --workspace --all-features
set TEST_ERR=%ERRORLEVEL%

echo.
echo Running built-in DIAGNOSTICS (20 checks)...
"target\release\projectx.exe" diagnostics
set DIAG_ERR=%ERRORLEVEL%

echo.
echo Report: data\reports\diagnostics_latest.json
echo DEMO trade cycles must be run manually on Capital.com DEMO.
echo Automated tests never use real-money LIVE orders.
echo.
pause
if not "%TEST_ERR%"=="0" exit /b %TEST_ERR%
exit /b %DIAG_ERR%
