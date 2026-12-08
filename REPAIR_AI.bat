@echo off
setlocal EnableExtensions EnableDelayedExpansion
title PROJECT X - REPAIR AI (OpenVINO GenAI)
cd /d "%~dp0"

echo ============================================
echo  PROJECT X - repair AI worker (0xC0000005)
echo ============================================
echo.
echo This upgrades OpenVINO GenAI to 2026.4.1+ and probes CPU/GPU safely.
echo Log: %CD%\logs\repair_ai.log
if not exist "logs" mkdir logs
echo ==== REPAIR_AI %DATE% %TIME% ====>> "logs\repair_ai.log"

set "VENV_PY=%CD%\ai_worker\.venv\Scripts\python.exe"
if not exist "%VENV_PY%" (
  echo [FAIL] ai_worker\.venv missing. Run INSTALL.bat first.
  pause
  exit /b 1
)

echo [INFO] Upgrading OpenVINO GenAI packages...
"%VENV_PY%" -m pip install -U "openvino==2026.4.1" "openvino-genai==2026.4.1.0" "openvino-tokenizers==2026.4.1.0" pillow numpy huggingface_hub >> "logs\repair_ai.log" 2>&1
if errorlevel 1 (
  echo [WARN] Exact pin failed - installing latest 2026.4+/2026.5...
  "%VENV_PY%" -m pip install -U "openvino>=2026.4.1" "openvino-genai>=2026.4.1.0" "openvino-tokenizers>=2026.4.1.0" >> "logs\repair_ai.log" 2>&1
)

echo [INFO] Versions:
"%VENV_PY%" -c "import openvino, openvino_genai; print('openvino', openvino.__version__); print('genai', openvino_genai.__version__)"
"%VENV_PY%" -c "import openvino, openvino_genai; print('openvino', openvino.__version__); print('genai', openvino_genai.__version__)" >> "logs\repair_ai.log" 2>&1
if errorlevel 1 (
  echo [FAIL] openvino_genai still not importable. See logs\repair_ai.log
  pause
  exit /b 1
)

set "MODEL_PATH="
if exist "data\runtime\model_path.txt" set /p MODEL_PATH=<data\runtime\model_path.txt
if not defined MODEL_PATH if exist "models\Qwen3-VL-8B-Instruct-int4-ov\config.json" set "MODEL_PATH=%CD%\models\Qwen3-VL-8B-Instruct-int4-ov"

if not defined MODEL_PATH (
  echo [WARN] Model folder not found. Run FETCH_MODEL.bat first.
  pause
  exit /b 1
)

echo [INFO] Probing CPU with %MODEL_PATH% ...
set "PROJECTX_CPU_FIRST=1"
set "PROJECTX_PREFER_GPU=0"
"%VENV_PY%" "ai_worker\probe_device.py" "%MODEL_PATH%" CPU
if errorlevel 1 (
  echo [FAIL] CPU probe failed. See output above / logs\repair_ai.log
  echo       Model may be incomplete or GenAI still too old.
  pause
  exit /b 1
)

echo [OK] CPU probe passed.
echo Next: START.bat then press S
echo.
pause
exit /b 0
