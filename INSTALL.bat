@echo off
setlocal EnableExtensions EnableDelayedExpansion
title PROJECT X — INSTALL
cd /d "%~dp0"

echo ============================================
echo  PROJECT X — LOCAL AI  INSTALLER
echo ============================================
echo.

REM --- Windows version check ---
ver | findstr /I "Windows" >nul
if errorlevel 1 (
  echo FAIL: Windows required.
  exit /b 1
)
echo [OK] Windows detected
for /f "tokens=4-5 delims=. " %%i in ('ver') do set VERSION=%%i.%%j
echo     version string: 
ver

REM --- Architecture ---
if /I not "%PROCESSOR_ARCHITECTURE%"=="AMD64" (
  echo FAIL: x64 required. Found %PROCESSOR_ARCHITECTURE%
  exit /b 1
)
echo [OK] Architecture AMD64

REM --- Hardware summary (no NVIDIA required) ---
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

REM --- Locate Qwen3-VL OpenVINO model (never re-download if valid) ---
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
if not defined MODEL_PATH if exist "%USERPROFILE%\.cache\huggingface\hub\models--OpenVINO--Qwen3-VL-8B-Instruct-int4-ov\snapshots" (
  for /d %%S in ("%USERPROFILE%\.cache\huggingface\hub\models--OpenVINO--Qwen3-VL-8B-Instruct-int4-ov\snapshots\*") do (
    if exist "%%S\config.json" set "MODEL_PATH=%%S"
  )
)

if defined MODEL_PATH (
  echo [OK] Found local model: %MODEL_PATH%
  echo %MODEL_PATH%> data\runtime\model_path.txt
  set "PROJECTX_MODEL_PATH=%MODEL_PATH%"
) else (
  echo [WARN] OpenVINO/Qwen3-VL-8B-Instruct-int4-ov not found locally.
  echo       Run FETCH_MODEL.bat to download into models\Qwen3-VL-8B-Instruct-int4-ov
  echo       Source: https://huggingface.co/OpenVINO/Qwen3-VL-8B-Instruct-int4-ov
  echo       Installer will NOT delete other projects or models.
  echo.
  choice /C YN /M "Download model now with FETCH_MODEL.bat"
  if not errorlevel 2 (
    call FETCH_MODEL.bat
    if exist "data\runtime\model_path.txt" set /p MODEL_PATH=<data\runtime\model_path.txt
    if defined MODEL_PATH set "PROJECTX_MODEL_PATH=%MODEL_PATH%"
  )
)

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
    exit /b 1
  )
)
rustc --version
cargo --version

REM --- Python ---
where python >nul 2>&1
if errorlevel 1 (
  echo [WARN] Python not on PATH. AI worker needs Python 3.10+ for OpenVINO GenAI.
) else (
  python --version
  echo [INFO] Preparing AI worker venv (idempotent)...
  if not exist "ai_worker\.venv" python -m venv ai_worker\.venv
  call ai_worker\.venv\Scripts\activate.bat
  python -m pip install --upgrade pip
  echo [INFO] Qwen3-VL needs OpenVINO GenAI 2026.x ^(not 2025.x^)
  python -m pip install -r ai_worker\requirements.txt
  if errorlevel 1 (
    echo [WARN] Pinned 2026.2.1 install failed — trying OpenVINO nightly pre-release...
    python -m pip install -U "huggingface_hub>=0.26.0" pillow numpy
    python -m pip install -U --pre --extra-index-url https://storage.openvinotoolkit.org/simple/wheels/nightly openvino openvino-tokenizers openvino-genai
    if errorlevel 1 (
      echo [WARN] OpenVINO GenAI still missing — AI will stay degraded until wheels install.
    ) else (
      echo [OK] AI worker Python deps ^(nightly OpenVINO^)
    )
  ) else (
    echo [OK] AI worker Python deps
  )
)

REM --- OCR (strongly recommended on Windows) ---
where tesseract >nul 2>&1
if errorlevel 1 (
  echo [WARN] Tesseract OCR not found — trying winget install...
  winget install --id UB-Mannheim.TesseractOCR -e --accept-package-agreements --accept-source-agreements
  where tesseract >nul 2>&1
  if errorlevel 1 (
    echo [WARN] Tesseract still missing. Local glyph OCR will be used ^(may be weaker^).
    echo       Install manually: winget install --id UB-Mannheim.TesseractOCR
    echo       Then reopen the terminal so PATH updates.
  ) else (
    echo [OK] Tesseract installed
    tesseract --version
  )
) else (
  echo [OK] Tesseract present
  tesseract --version
)

REM --- Default settings (do not overwrite existing) ---
if not exist "config\settings.json" (
  echo [INFO] Writing default config\settings.json
  copy /Y "config\settings.example.json" "config\settings.json" >nul 2>&1
)

REM --- SQLite DB via binary init ---
echo [INFO] Building PROJECT X (release)...
cargo build --release -p projectx-core
if errorlevel 1 (
  echo FAIL: cargo build failed
  exit /b 1
)

if exist "target\release\projectx.exe" (
  "target\release\projectx.exe" init
  "target\release\projectx.exe" doctor
  echo [INFO] Running initial diagnostics...
  "target\release\projectx.exe" diagnostics > "data\reports\install_diagnostics.json"
) else (
  echo FAIL: projectx.exe missing after build
  exit /b 1
)

echo.
echo ============================================
echo  INSTALL COMPLETE
echo  Start with START.bat
echo  Models already on disk were left untouched.
echo ============================================
exit /b 0
