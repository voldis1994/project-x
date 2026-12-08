@echo off
setlocal EnableExtensions
title PROJECT X — START
cd /d "%~dp0"

if not exist "target\release\projectx.exe" (
  echo projectx.exe not found — running INSTALL.bat first...
  call INSTALL.bat
  if errorlevel 1 exit /b 1
) else (
  echo [INFO] Rebuilding release binary so UI/hotkeys stay current...
  cargo build --release -p projectx-core
  if errorlevel 1 (
    echo [WARN] rebuild failed — using existing projectx.exe
  )
)

if exist "data\runtime\model_path.txt" (
  set /p PROJECTX_MODEL_PATH=<data\runtime\model_path.txt
)
if not defined PROJECTX_MODEL_PATH (
  echo [WARN] No local Qwen3-VL model path yet.
  echo       Run FETCH_MODEL.bat  ^(downloads OpenVINO/Qwen3-VL-8B-Instruct-int4-ov^)
)

if exist "ai_worker\.venv\Scripts\python.exe" (
  set "PROJECTX_PYTHON=ai_worker\.venv\Scripts\python.exe"
)

set RUST_LOG=info
echo Opening agent Capital.com workspace (dedicated browser profile)...
"target\release\projectx.exe" open-workspace
echo Starting PROJECT X — single entrypoint launches all modules...
"target\release\projectx.exe" run
exit /b %ERRORLEVEL%
