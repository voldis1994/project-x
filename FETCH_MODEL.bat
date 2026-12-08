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
echo This does NOT delete other models or projects.
echo.

if not exist "models" mkdir models
if not exist "data\runtime" mkdir data\runtime

REM Already present?
if exist "models\Qwen3-VL-8B-Instruct-int4-ov\openvino_model.xml" goto :found
if exist "models\Qwen3-VL-8B-Instruct-int4-ov\config.json" (
  dir /b "models\Qwen3-VL-8B-Instruct-int4-ov\*.xml" >nul 2>&1 && goto :found
)

REM Prefer huggingface-cli if available
where huggingface-cli >nul 2>&1
if not errorlevel 1 (
  echo [INFO] Downloading via huggingface-cli ...
  huggingface-cli download OpenVINO/Qwen3-VL-8B-Instruct-int4-ov --local-dir "models\Qwen3-VL-8B-Instruct-int4-ov"
  if errorlevel 1 (
    echo [WARN] huggingface-cli download failed.
  ) else (
    goto :found
  )
)

REM Try Python huggingface_hub
where python >nul 2>&1
if not errorlevel 1 (
  echo [INFO] Trying Python huggingface_hub ...
  python -c "from huggingface_hub import snapshot_download; snapshot_download(repo_id='OpenVINO/Qwen3-VL-8B-Instruct-int4-ov', local_dir=r'models\Qwen3-VL-8B-Instruct-int4-ov')"
  if errorlevel 1 (
    echo [WARN] pip install huggingface_hub then re-run FETCH_MODEL.bat
    python -m pip install -U huggingface_hub
    python -c "from huggingface_hub import snapshot_download; snapshot_download(repo_id='OpenVINO/Qwen3-VL-8B-Instruct-int4-ov', local_dir=r'models\Qwen3-VL-8B-Instruct-int4-ov')"
  )
  if exist "models\Qwen3-VL-8B-Instruct-int4-ov\config.json" goto :found
)

echo.
echo [FAIL] Could not download automatically.
echo Manual steps:
echo   1. Open https://huggingface.co/OpenVINO/Qwen3-VL-8B-Instruct-int4-ov
echo   2. Download / clone into:
echo      %CD%\models\Qwen3-VL-8B-Instruct-int4-ov
echo   3. Or set PROJECTX_MODEL_PATH to that folder and re-run INSTALL.bat
echo.
exit /b 1

:found
set "MODEL_PATH=%CD%\models\Qwen3-VL-8B-Instruct-int4-ov"
echo [OK] Model at %MODEL_PATH%
echo %MODEL_PATH%> data\runtime\model_path.txt
echo Wrote data\runtime\model_path.txt
echo.
echo Next: run INSTALL.bat (if needed) then START.bat
exit /b 0
