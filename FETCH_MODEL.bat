@echo off
setlocal EnableExtensions EnableDelayedExpansion
title PROJECT X - FETCH Qwen3-VL OpenVINO model
cd /d "%~dp0"

echo ============================================
echo  PROJECT X - fetch local Qwen3-VL model
echo ============================================
echo.
echo Target: OpenVINO/Qwen3-VL-8B-Instruct-int4-ov
echo Folder: %CD%\models\Qwen3-VL-8B-Instruct-int4-ov
echo Size:   about 5.5 GB  (needs disk space + network)
echo This does NOT delete other models or projects.
echo.
echo Log file: %CD%\logs\fetch_model.log
if not exist "logs" mkdir logs
echo ==== FETCH_MODEL %DATE% %TIME% ====>> "logs\fetch_model.log"

if not exist "models" mkdir models
if not exist "data\runtime" mkdir data\runtime
if not exist "ai_worker" mkdir ai_worker

call :check_found
if defined FOUND goto :found

REM Prefer 3.12/3.11 for venv when available.
set "PYLAUNCH="
where py >nul 2>&1
if not errorlevel 1 (
  py -3.12 -c "import sys" >nul 2>&1 && set "PYLAUNCH=py -3.12"
  if not defined PYLAUNCH py -3.11 -c "import sys" >nul 2>&1 && set "PYLAUNCH=py -3.11"
  if not defined PYLAUNCH py -3 -c "import sys" >nul 2>&1 && set "PYLAUNCH=py -3"
)
if not defined PYLAUNCH (
  where python >nul 2>&1
  if not errorlevel 1 set "PYLAUNCH=python"
)
if not defined PYLAUNCH (
  echo [FAIL] Python 3.11+ not found on PATH.
  echo [FAIL] Python not found>> "logs\fetch_model.log"
  goto :fail
)

set "VENV_PY=%CD%\ai_worker\.venv\Scripts\python.exe"
if not exist "%VENV_PY%" (
  echo [INFO] Creating ai_worker\.venv with %PYLAUNCH% ...
  echo [INFO] Creating venv with %PYLAUNCH%>> "logs\fetch_model.log"
  %PYLAUNCH% -m venv "ai_worker\.venv" >> "logs\fetch_model.log" 2>&1
)
if not exist "%VENV_PY%" (
  echo [FAIL] Could not create ai_worker\.venv
  echo [FAIL] venv missing after create>> "logs\fetch_model.log"
  goto :fail
)

echo [INFO] Using %VENV_PY%
echo [INFO] Installing huggingface_hub BEFORE download ...
"%VENV_PY%" -m pip install --upgrade pip >> "logs\fetch_model.log" 2>&1
"%VENV_PY%" -m pip install -U "huggingface_hub>=0.26.0" >> "logs\fetch_model.log" 2>&1
if errorlevel 1 (
  echo [FAIL] Could not install huggingface_hub into the project venv.
  echo See logs\fetch_model.log
  goto :fail
)

echo [INFO] Downloading model (this can take a long time) ...
echo [INFO] snapshot_download start>> "logs\fetch_model.log"
"%VENV_PY%" -c "from huggingface_hub import snapshot_download; p=snapshot_download(repo_id='OpenVINO/Qwen3-VL-8B-Instruct-int4-ov', local_dir=r'models\\Qwen3-VL-8B-Instruct-int4-ov'); print('downloaded', p)" >> "logs\fetch_model.log" 2>&1
if errorlevel 1 (
  echo [FAIL] snapshot_download failed. See logs\fetch_model.log
  goto :fail
)

call :check_found
if defined FOUND goto :found
echo [FAIL] Download finished but model markers were not found.
goto :fail

:found
set "MODEL_PATH=%CD%\models\Qwen3-VL-8B-Instruct-int4-ov"
echo [OK] Model at %MODEL_PATH%
echo %MODEL_PATH%> data\runtime\model_path.txt
echo Wrote data\runtime\model_path.txt
echo [OK] %MODEL_PATH%>> "logs\fetch_model.log"
echo.
echo Next:
echo   1. INSTALL.bat
echo   2. START.bat
echo   3. Press S to start  (F-keys often blocked on MSI/CMD)
echo.
pause
exit /b 0

:fail
echo.
echo Manual steps:
echo   1. Open https://huggingface.co/OpenVINO/Qwen3-VL-8B-Instruct-int4-ov
echo   2. Put files in:
echo      %CD%\models\Qwen3-VL-8B-Instruct-int4-ov
echo   3. Re-run FETCH_MODEL.bat
echo   4. Or set PROJECTX_MODEL_PATH to that folder
echo.
echo Full log: %CD%\logs\fetch_model.log
echo.
pause
exit /b 1

:check_found
set "FOUND="
if exist "models\Qwen3-VL-8B-Instruct-int4-ov\openvino_model.xml" set "FOUND=1"
if exist "models\Qwen3-VL-8B-Instruct-int4-ov\openvino_language_model.xml" set "FOUND=1"
if not defined FOUND if exist "models\Qwen3-VL-8B-Instruct-int4-ov\config.json" (
  dir /b "models\Qwen3-VL-8B-Instruct-int4-ov\*.xml" >nul 2>&1 && set "FOUND=1"
)
exit /b 0
