#!/usr/bin/env python3
"""Point config/settings.json ai.worker_python at the project venv."""
from __future__ import annotations

import json
import sys
from pathlib import Path


def main() -> int:
    root = Path(__file__).resolve().parent.parent
    settings = root / "config" / "settings.json"
    venv_py = root / "ai_worker" / ".venv" / "Scripts" / "python.exe"
    if not venv_py.is_file():
        venv_py = root / "ai_worker" / ".venv" / "bin" / "python"
    if not venv_py.is_file():
        print("venv python missing", file=sys.stderr)
        return 1
    if not settings.is_file():
        print("settings.json missing — skip")
        return 0
    data = json.loads(settings.read_text(encoding="utf-8"))
    data.setdefault("ai", {})["worker_python"] = str(venv_py)
    settings.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
    print("worker_python=", venv_py)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
