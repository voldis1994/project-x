@echo off
setlocal EnableExtensions EnableDelayedExpansion
title PROJECT X — FETCH Qwen3-VL OpenVINO model
cd /d "%~dp0"

echo ============================================
echo  PROJECT X — fetch local Qwen3-VL model
echo ============================================
echo.
echo Target: OpenVINO/Qwen3-VL-8B-Instruct-int4-ov
echo Folder: %CD%\models\Qwen3-VL-8B-Instruct-int4-ov
echo Size:   ~5.5 GB  (needs disk space + network)
echo This does NOT delete other models or projects.
echo.

if not exist "models" mkdir models
if not exist "data\runtime" mkdir data\runtime
if not exist "ai_worker" mkdir ai_worker

REM Already present?
call :check_found
if defined FOUND goto :found

REM Bootstrap a dedicated venv so pip is always writable (avoids ModuleNotFoundError).
set "VENV_PY=ai_worker\.venv\Scripts\python.exe"
if not exist "%VENV_PY%" (
  echo [INFO] Creating ai_worker\.venv ...
  where py >nul 2>&1
  if not errorlevel 1 (
    py -3 -m venv ai_worker\.venv
  ) else (
    where python >nul 2>&1
    if errorlevel 1 (
      echo [FAIL] Python 3.11+ not found on PATH.
      goto :manual
    )
    python -m venv ai_worker\.venv
  )
)
if not exist "%VENV_PY%" (
  echo [FAIL] Could not create ai_worker\.venv
  goto :manual
)

echo [INFO] Using %VENV_PY%
echo [INFO] Installing huggingface_hub BEFORE download ...
"%VENV_PY%" -m pip install --upgrade pip
"%VENV_PY%" -m pip install -U "huggingface_hub>=0.26.0"
if errorlevel 1 (
  echo [FAIL] Could not install huggingface_hub into the project venv.
  goto :manual
)

echo [INFO] Downloading model ^(this can take a long time^) ...
"%VENV_PY%" -c "from huggingface_hub import snapshot_download; p=snapshot_download(repo_id='OpenVINO/Qwen3-VL-8B-Instruct-int4-ov', local_dir=r'models\\Qwen3-VL-8B-Instruct-int4-ov'); print('downloaded', p)"
if errorlevel 1 (
  echo [FAIL] snapshot_download failed.
  goto :manual
)

call :check_found
if defined FOUND goto :found
echo [FAIL] Download finished but model markers were not found.
goto :manual

:found
set "MODEL_PATH=%CD%\models\Qwen3-VL-8B-Instruct-int4-ov"
echo [OK] Model at %MODEL_PATH%
echo %MODEL_PATH%> data\runtime\model_path.txt
echo Wrote data\runtime\model_path.txt
echo.
echo Next:
echo   1. INSTALL.bat   ^(needs OpenVINO GenAI 2026.x for Qwen3-VL^)
echo   2. START.bat
echo   3. Press S to start  ^(F-keys often blocked on MSI/CMD^)
exit /b 0

:manual
echo.
echo Manual steps:
echo   1. Open https://huggingface.co/OpenVINO/Qwen3-VL-8B-Instruct-int4-ov
echo   2. Put files in:
echo      %CD%\models\Qwen3-VL-8B-Instruct-int4-ov
echo   3. Re-run FETCH_MODEL.bat
echo   4. Or set PROJECTX_MODEL_PATH to that folder
echo.
exit /b 1

:check_found
set "FOUND="
if exist "models\Qwen3-VL-8B-Instruct-int4-ov\openvino_model.xml" set "FOUND=1"
if exist "models\Qwen3-VL-8B-Instruct-int4-ov\openvino_language_model.xml" set "FOUND=1"
if not defined FOUND if exist "models\Qwen3-VL-8B-Instruct-int4-ov\config.json" (
  dir /b "models\Qwen3-VL-8B-Instruct-int4-ov\*.xml" >nul 2>&1 && set "FOUND=1"
)
exit /b 0
