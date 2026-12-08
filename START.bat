@echo off
setlocal EnableExtensions
title PROJECT X - START
cd /d "%~dp0"

if not exist "target\release\projectx.exe" (
  echo projectx.exe not found - running INSTALL.bat first...
  call "%~dp0INSTALL.bat"
  if errorlevel 1 (
    echo INSTALL failed.
    pause
    exit /b 1
  )
) else (
  echo [INFO] Rebuilding release binary so UI/hotkeys stay current...
  cargo build --release -p projectx-core
  if errorlevel 1 (
    echo [WARN] rebuild failed - using existing projectx.exe
  )
)

if not exist "target\release\projectx.exe" (
  echo FAIL: target\release\projectx.exe still missing
  pause
  exit /b 1
)

if exist "data\runtime\model_path.txt" (
  set /p PROJECTX_MODEL_PATH=<data\runtime\model_path.txt
)
if not defined PROJECTX_MODEL_PATH (
  echo [WARN] No local Qwen3-VL model path yet.
  echo       Run FETCH_MODEL.bat first if you need AI / LONGER TRADE.
)

if exist "ai_worker\.venv\Scripts\python.exe" (
  set "PROJECTX_PYTHON=%CD%\ai_worker\.venv\Scripts\python.exe"
)
if exist "%ProgramFiles%\Tesseract-OCR\tesseract.exe" (
  set "PATH=%ProgramFiles%\Tesseract-OCR;%PATH%"
  set "PROJECTX_TESSERACT=%ProgramFiles%\Tesseract-OCR\tesseract.exe"
)

set RUST_LOG=info
echo Opening agent Capital.com workspace (dedicated browser profile)...
"target\release\projectx.exe" open-workspace
echo Starting PROJECT X - press S to START inside the panel (not F1)...
"target\release\projectx.exe" run
set ERR=%ERRORLEVEL%
echo.
echo projectx exited with code %ERR%
pause
exit /b %ERR%
