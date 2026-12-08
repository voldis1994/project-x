#!/usr/bin/env bash
set -euo pipefail
for f in INSTALL.bat START.bat STOP.bat TEST.bat README.md Cargo.toml ai_worker/worker.py; do
  test -f "$f" || { echo "missing $f"; exit 1; }
done
grep -q "Qwen3-VL" INSTALL.bat
grep -q "NVIDIA" INSTALL.bat
echo "install script checks OK"
