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

REM --- Soft OS check (never hard-fail on locale ver strings) ---
echo [OK] Running on:
ver
ver >> "logs\install.log"

REM --- Architecture ---
if /I "%PROCESSOR_ARCHITECTURE%"=="x86" if not defined PROCESSOR_ARCHITEW6432 (
  echo FAIL: x64 Windows required. Found 32-bit.
  echo FAIL: 32-bit>> "logs\install.log"
  goto :fail
)
echo [OK] Architecture %PROCESSOR_ARCHITECTURE%

echo [INFO] Target profile: MSI Prestige 14 AI Evo / Intel Core Ultra / Intel GPU+NPU / 16GB
echo [INFO] NVIDIA CUDA is NOT required

REM --- Create dirs without deleting user data ---
if not exist "config" mkdir config
if not exist "data" mkdir data
if not exist "data\runtime" mkdir data\runtime
if not exist "data\reports" mkdir data\reports
if not exist "logs" mkdir logs
if not exist "models" mkdir models
if not exist "tests\fixtures" mkdir tests\fixtures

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

REM --- Python / AI worker ---
where python >nul 2>&1
if errorlevel 1 (
  where py >nul 2>&1
  if errorlevel 1 (
    echo [WARN] Python not on PATH. AI worker needs Python 3.10+.
  ) else (
    set "PYLAUNCH=py -3"
  )
) else (
  set "PYLAUNCH=python"
)

if defined PYLAUNCH (
  %PYLAUNCH% --version
  echo [INFO] Preparing AI worker venv ...
  if not exist "ai_worker\.venv\Scripts\python.exe" %PYLAUNCH% -m venv "ai_worker\.venv"
  if exist "ai_worker\.venv\Scripts\activate.bat" call "ai_worker\.venv\Scripts\activate.bat"
  python -m pip install --upgrade pip >> "logs\install.log" 2>&1
  echo [INFO] Qwen3-VL needs OpenVINO GenAI 2026.x (not 2025.x)
  python -m pip install -r ai_worker\requirements.txt >> "logs\install.log" 2>&1
  if errorlevel 1 (
    echo [WARN] Pinned 2026.2.1 install failed - trying OpenVINO nightly...
    python -m pip install -U "huggingface_hub>=0.26.0" pillow numpy >> "logs\install.log" 2>&1
    python -m pip install -U --pre --extra-index-url https://storage.openvinotoolkit.org/simple/wheels/nightly openvino openvino-tokenizers openvino-genai >> "logs\install.log" 2>&1
    if errorlevel 1 (
      echo [WARN] OpenVINO GenAI still missing - AI will stay degraded. See logs\install.log
    ) else (
      echo [OK] AI worker Python deps (nightly OpenVINO)
    )
  ) else (
    echo [OK] AI worker Python deps
  )
)

REM --- OCR optional ---
where tesseract >nul 2>&1
if errorlevel 1 (
  echo [WARN] Tesseract OCR not found - trying winget install...
  winget install --id UB-Mannheim.TesseractOCR -e --accept-package-agreements --accept-source-agreements
  where tesseract >nul 2>&1
  if errorlevel 1 (
    echo [WARN] Tesseract still missing. Glyph OCR fallback will be used.
  ) else (
    echo [OK] Tesseract installed
  )
) else (
  echo [OK] Tesseract present
)

REM --- Default settings ---
if not exist "config\settings.json" (
  echo [INFO] Writing default config\settings.json
  copy /Y "config\settings.example.json" "config\settings.json" >nul 2>&1
)

REM --- Build ---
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
