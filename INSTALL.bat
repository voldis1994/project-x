@echo off
setlocal EnableExtensions EnableDelayedExpansion
title PROJECT X - INSTALL
cd /d "%~dp0"

echo ============================================
echo  PROJECT X - LOCAL AI  INSTALLER
echo ============================================
echo.
echo Log file: %CD%\logs\install.log
if not exist "logs" mkdir logs
echo ==== INSTALL %DATE% %TIME% ====>> "logs\install.log"

echo [OK] Running on:
ver
ver >> "logs\install.log"

if /I "%PROCESSOR_ARCHITECTURE%"=="x86" if not defined PROCESSOR_ARCHITEW6432 (
  echo FAIL: x64 Windows required. Found 32-bit.
  echo FAIL: 32-bit>> "logs\install.log"
  goto :fail
)
echo [OK] Architecture %PROCESSOR_ARCHITECTURE%

echo [INFO] Target profile: MSI Prestige 14 AI Evo / Intel Core Ultra / Intel GPU+NPU / 16GB
echo [INFO] NVIDIA CUDA is NOT required

if not exist "config" mkdir config
if not exist "data" mkdir data
if not exist "data\runtime" mkdir data\runtime
if not exist "data\reports" mkdir data\reports
if not exist "logs" mkdir logs
if not exist "models" mkdir models
if not exist "tests\fixtures" mkdir tests\fixtures
if not exist "ai_worker" mkdir ai_worker

REM --- Locate Qwen3-VL OpenVINO model ---
set "MODEL_PATH="
if defined PROJECTX_MODEL_PATH if exist "%PROJECTX_MODEL_PATH%" set "MODEL_PATH=%PROJECTX_MODEL_PATH%"
if not defined MODEL_PATH if exist "data\runtime\model_path.txt" (
  set /p MODEL_PATH=<data\runtime\model_path.txt
)
if defined MODEL_PATH if not exist "%MODEL_PATH%" set "MODEL_PATH="
if not defined MODEL_PATH if exist "%USERPROFILE%\OpenVINO\Qwen3-VL-8B-Instruct-int4-ov\openvino_model.xml" set "MODEL_PATH=%USERPROFILE%\OpenVINO\Qwen3-VL-8B-Instruct-int4-ov"
if not defined MODEL_PATH if exist "%USERPROFILE%\OpenVINO\Qwen3-VL-8B-Instruct-int4-ov\config.json" set "MODEL_PATH=%USERPROFILE%\OpenVINO\Qwen3-VL-8B-Instruct-int4-ov"
if not defined MODEL_PATH if exist "%USERPROFILE%\models\Qwen3-VL-8B-Instruct-int4-ov\config.json" set "MODEL_PATH=%USERPROFILE%\models\Qwen3-VL-8B-Instruct-int4-ov"
if not defined MODEL_PATH if exist "models\Qwen3-VL-8B-Instruct-int4-ov\config.json" set "MODEL_PATH=%CD%\models\Qwen3-VL-8B-Instruct-int4-ov"
if not defined MODEL_PATH if exist "C:\Users\Public\Models\Qwen3-VL-8B-Instruct-int4-ov\config.json" set "MODEL_PATH=C:\Users\Public\Models\Qwen3-VL-8B-Instruct-int4-ov"
if not defined MODEL_PATH if exist "%USERPROFILE%\Downloads\Qwen3-VL-8B-Instruct-int4-ov\config.json" set "MODEL_PATH=%USERPROFILE%\Downloads\Qwen3-VL-8B-Instruct-int4-ov"

if defined MODEL_PATH (
  echo [OK] Found local model: %MODEL_PATH%
  echo %MODEL_PATH%> data\runtime\model_path.txt
  set "PROJECTX_MODEL_PATH=%MODEL_PATH%"
) else (
  echo [WARN] OpenVINO/Qwen3-VL-8B-Instruct-int4-ov not found locally.
  echo       Run FETCH_MODEL.bat first ^(about 5.5 GB download^).
  echo       Source: https://huggingface.co/OpenVINO/Qwen3-VL-8B-Instruct-int4-ov
  echo.
  echo Press Y to run FETCH_MODEL.bat now, or N to continue without AI model.
  choice /C YN /N /M "Download model now [Y/N]? "
  if errorlevel 2 goto :after_model
  if errorlevel 1 (
    call "%~dp0FETCH_MODEL.bat"
    if exist "data\runtime\model_path.txt" set /p MODEL_PATH=<data\runtime\model_path.txt
    if defined MODEL_PATH set "PROJECTX_MODEL_PATH=%MODEL_PATH%"
  )
)
:after_model

REM --- Rust toolchain ---
where rustc >nul 2>&1
if errorlevel 1 (
  echo [INFO] Rust not found. Installing rustup...
  curl -sSf -o "%TEMP%\rustup-init.exe" https://static.rust-lang.org/rustup/dist/x86_64-pc-windows-msvc/rustup-init.exe
  if exist "%TEMP%\rustup-init.exe" (
    "%TEMP%\rustup-init.exe" -y --default-toolchain stable
    set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
  ) else (
    echo FAIL: could not download rustup-init.exe
    goto :fail
  )
)
where rustc >nul 2>&1
if errorlevel 1 (
  echo FAIL: rustc still not on PATH. Open a NEW cmd after rustup, then re-run INSTALL.bat
  goto :fail
)
rustc --version
cargo --version

REM --- Prefer Python 3.12/3.11 for OpenVINO wheels; 3.14 also OK if wheels exist ---
set "PYLAUNCH="
where py >nul 2>&1
if not errorlevel 1 (
  py -3.12 -c "import sys" >nul 2>&1 && set "PYLAUNCH=py -3.12"
  if not defined PYLAUNCH py -3.11 -c "import sys" >nul 2>&1 && set "PYLAUNCH=py -3.11"
  if not defined PYLAUNCH py -3.13 -c "import sys" >nul 2>&1 && set "PYLAUNCH=py -3.13"
  if not defined PYLAUNCH py -3 -c "import sys" >nul 2>&1 && set "PYLAUNCH=py -3"
)
if not defined PYLAUNCH (
  where python >nul 2>&1
  if not errorlevel 1 set "PYLAUNCH=python"
)

if not defined PYLAUNCH (
  echo [WARN] Python not on PATH. AI worker needs Python 3.11+.
  goto :after_python
)

echo [INFO] Using Python launcher: %PYLAUNCH%
%PYLAUNCH% --version
echo [INFO] Preparing AI worker venv ...
if exist "ai_worker\.venv\Scripts\python.exe" (
  echo [INFO] Reusing existing ai_worker\.venv
) else (
  %PYLAUNCH% -m venv "ai_worker\.venv"
)
if not exist "ai_worker\.venv\Scripts\python.exe" (
  echo [FAIL] Could not create ai_worker\.venv
  goto :fail
)

set "VENV_PY=%CD%\ai_worker\.venv\Scripts\python.exe"
set "PROJECTX_PYTHON=%VENV_PY%"
"%VENV_PY%" -m pip install --upgrade pip >> "logs\install.log" 2>&1
echo [INFO] Qwen3-VL needs OpenVINO GenAI 2026.4+ (2026.2 can crash with 0xC0000005)
"%VENV_PY%" -m pip install -r ai_worker\requirements.txt >> "logs\install.log" 2>&1
if errorlevel 1 (
  echo [WARN] Pinned 2026.4.1 install failed - trying newer OpenVINO GenAI...
  "%VENV_PY%" -m pip install -U "huggingface_hub>=0.26.0" pillow numpy >> "logs\install.log" 2>&1
  "%VENV_PY%" -m pip install -U "openvino>=2026.4.1" "openvino-tokenizers>=2026.4.1.0" "openvino-genai>=2026.4.1.0" >> "logs\install.log" 2>&1
  if errorlevel 1 (
    echo [WARN] Stable wheels failed - trying OpenVINO nightly...
    "%VENV_PY%" -m pip install -U --pre --extra-index-url https://storage.openvinotoolkit.org/simple/wheels/nightly openvino openvino-tokenizers openvino-genai >> "logs\install.log" 2>&1
  )
)

echo [INFO] Smoke-testing openvino_genai import ...
"%VENV_PY%" -c "import openvino_genai, openvino; print('openvino', openvino.__version__); print('genai_ok')" >> "logs\install.log" 2>&1
if errorlevel 1 (
  echo [WARN] openvino_genai import FAILED - AI will stay degraded. See logs\install.log
  echo        Tip: install Python 3.12 from python.org, delete ai_worker\.venv, re-run INSTALL.bat
) else (
  echo [OK] AI worker Python deps (openvino_genai imports)
)

REM Point settings at the venv python so START does not use bare system python.
"%VENV_PY%" "ai_worker\wire_settings_python.py" >> "logs\install.log" 2>&1


:after_python

REM --- OCR: add common install dirs so winget result is visible in THIS session ---
if exist "%ProgramFiles%\Tesseract-OCR\tesseract.exe" set "PATH=%ProgramFiles%\Tesseract-OCR;%PATH%"
if exist "%LOCALAPPDATA%\Programs\Tesseract-OCR\tesseract.exe" set "PATH=%LOCALAPPDATA%\Programs\Tesseract-OCR;%PATH%"

where tesseract >nul 2>&1
if errorlevel 1 (
  if exist "%ProgramFiles%\Tesseract-OCR\tesseract.exe" (
    echo [OK] Tesseract found at Program Files (PATH updated for this session)
  ) else (
    echo [WARN] Tesseract OCR not found - trying winget install...
    winget install --id UB-Mannheim.TesseractOCR -e --accept-package-agreements --accept-source-agreements
    if exist "%ProgramFiles%\Tesseract-OCR\tesseract.exe" set "PATH=%ProgramFiles%\Tesseract-OCR;%PATH%"
    if exist "%LOCALAPPDATA%\Programs\Tesseract-OCR\tesseract.exe" set "PATH=%LOCALAPPDATA%\Programs\Tesseract-OCR;%PATH%"
    where tesseract >nul 2>&1
    if errorlevel 1 (
      if exist "%ProgramFiles%\Tesseract-OCR\tesseract.exe" (
        echo [OK] Tesseract installed (absolute path)
        set "PROJECTX_TESSERACT=%ProgramFiles%\Tesseract-OCR\tesseract.exe"
      ) else (
        echo [WARN] Tesseract still missing. Glyph OCR fallback will be used.
        echo       After reboot/new CMD, PATH usually picks it up.
      )
    ) else (
      echo [OK] Tesseract installed
    )
  )
) else (
  echo [OK] Tesseract present
)

if not exist "config\settings.json" (
  echo [INFO] Writing default config\settings.json
  copy /Y "config\settings.example.json" "config\settings.json" >nul 2>&1
)

echo [INFO] Building PROJECT X (release)...
cargo build --release -p projectx-core >> "logs\install.log" 2>&1
if errorlevel 1 (
  echo FAIL: cargo build failed. See logs\install.log
  goto :fail
)

if exist "target\release\projectx.exe" (
  "target\release\projectx.exe" init
  "target\release\projectx.exe" doctor
  echo [INFO] Running initial diagnostics...
  "target\release\projectx.exe" diagnostics > "data\reports\install_diagnostics.json"
) else (
  echo FAIL: projectx.exe missing after build
  goto :fail
)

echo.
echo ============================================
echo  INSTALL COMPLETE
echo  Start with START.bat
echo  Then press S  (not F1)
echo  If AI fails: type  type logs\ai_worker.err.log
echo ============================================
echo.
pause
exit /b 0

:fail
echo.
echo INSTALL failed. Full log: %CD%\logs\install.log
echo.
pause
exit /b 1
