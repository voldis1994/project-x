#!/usr/bin/env python3
"""PROJECT X local AI worker — OpenVINO GenAI Qwen3-VL bridge.

Rust CORE owns the main loop. This process only answers JSON-lines RPCs:
  {"cmd":"status"}
  {"cmd":"load","model_path":"..."}
  {"cmd":"generate","request":{...}}
  {"cmd":"shutdown"}

Never downloads the model if a local path is valid. Prefers GPU, falls back to CPU.
"""

from __future__ import annotations

import faulthandler
import json
import os
import subprocess
import sys
import time
import traceback
import uuid
from datetime import datetime, timezone
from pathlib import Path
from typing import Any, Dict, List, Optional

faulthandler.enable(all_threads=True)

MODEL = None
PIPE = None
DEVICE = "uninitialized"
MODEL_PATH: Optional[str] = None
LAST_ERROR: Optional[str] = None
COLD = True
GENAI_VERSION: Optional[str] = None

# Windows STATUS_ACCESS_VIOLATION — OpenVINO native crash (uncatchable in-process).
WIN_ACCESS_VIOLATION = 3221225477


def now() -> str:
    return datetime.now(timezone.utc).isoformat()


def reply(obj: Dict[str, Any]) -> None:
    sys.stdout.write(json.dumps(obj, ensure_ascii=False) + "\n")
    sys.stdout.flush()


def status() -> Dict[str, Any]:
    return {
        "ready": True,
        "model_loaded": MODEL is not None or PIPE is not None,
        "device": DEVICE,
        "model_path": MODEL_PATH,
        "last_error": LAST_ERROR,
        "cold_start": COLD,
        "genai_version": GENAI_VERSION,
    }


def try_import_openvino() -> bool:
    global GENAI_VERSION, LAST_ERROR
    try:
        import openvino_genai

        GENAI_VERSION = getattr(openvino_genai, "__version__", "unknown")
        # Qwen3-VL VLMPipeline support landed in 2026.3.
        if GENAI_VERSION.startswith("2025.") or GENAI_VERSION.startswith("2026.0") or GENAI_VERSION.startswith("2026.1") or GENAI_VERSION.startswith("2026.2"):
            LAST_ERROR = (
                f"openvino_genai {GENAI_VERSION} is too old for Qwen3-VL "
                "(need >=2026.3). Re-run INSTALL.bat after updating ai_worker/requirements.txt"
            )
            return False
        return True
    except Exception as e:  # noqa: BLE001
        LAST_ERROR = f"openvino_genai import failed: {e}"
        return False


def _probe_device(model_path: str, device: str) -> Dict[str, Any]:
    """Run VLMPipeline construction in a child process so AV cannot kill this worker."""
    probe = Path(__file__).with_name("probe_device.py")
    try:
        proc = subprocess.run(
            [sys.executable, str(probe), model_path, device],
            capture_output=True,
            text=True,
            timeout=300,
            env={**os.environ, "PYTHONIOENCODING": "utf-8", "PYTHONUTF8": "1"},
        )
    except subprocess.TimeoutExpired:
        return {"ok": False, "device": device, "error": "probe timed out (300s)"}
    except Exception as e:  # noqa: BLE001
        return {"ok": False, "device": device, "error": f"probe spawn failed: {e}"}

    code = proc.returncode or 0
    # On Windows, unsigned 32-bit AV code may appear as negative signed int.
    if code < 0:
        code_u = code + (1 << 32)
    else:
        code_u = code
    if code_u == WIN_ACCESS_VIOLATION or code == -1073741819:
        return {
            "ok": False,
            "device": device,
            "error": f"native crash 0xC0000005 on {device} (upgrade OpenVINO GenAI >=2026.4 or use CPU)",
        }
    line = (proc.stdout or "").strip().splitlines()
    if line:
        try:
            return json.loads(line[-1])
        except json.JSONDecodeError:
            pass
    err = (proc.stderr or proc.stdout or "").strip()[-500:]
    return {
        "ok": False,
        "device": device,
        "error": err or f"probe exit={code}",
    }


def _device_order(prefer_gpu: bool, allow_cpu: bool) -> List[str]:
    # CPU first on Windows by default — Intel GPU/NPU plugins are the usual AV source.
    prefer_cpu_first = os.environ.get("PROJECTX_CPU_FIRST", "1" if os.name == "nt" else "0") == "1"
    devices: List[str] = []
    if prefer_cpu_first and allow_cpu:
        devices.append("CPU")
    if prefer_gpu:
        devices.extend(["GPU", "GPU.0"])
    if allow_cpu and "CPU" not in devices:
        devices.append("CPU")
    # De-dupe preserve order
    seen = set()
    out: List[str] = []
    for d in devices:
        if d not in seen:
            seen.add(d)
            out.append(d)
    return out


def load_model(path: str) -> Dict[str, Any]:
    global MODEL, PIPE, DEVICE, MODEL_PATH, LAST_ERROR, COLD
    MODEL_PATH = path or os.environ.get("PROJECTX_MODEL_PATH")
    prefer_gpu = os.environ.get("PROJECTX_PREFER_GPU", "1") == "1"
    allow_cpu = os.environ.get("PROJECTX_ALLOW_CPU", "1") == "1"

    if not MODEL_PATH or not os.path.exists(MODEL_PATH):
        LAST_ERROR = f"model path missing: {MODEL_PATH!r}"
        DEVICE = "missing-model"
        return {"ok": False, "error": LAST_ERROR, "device": DEVICE}

    if not try_import_openvino():
        DEVICE = "deps-missing"
        return {"ok": False, "error": LAST_ERROR or "openvino_genai not installed", "device": DEVICE}

    devices = _device_order(prefer_gpu, allow_cpu)
    last = None
    safe_devices: List[str] = []
    for dev in devices:
        probe = _probe_device(MODEL_PATH, dev)
        if probe.get("ok"):
            safe_devices.append(dev)
        else:
            last = f"{dev}: {probe.get('error')}"
            sys.stderr.write(f"[probe] {last}\n")
            sys.stderr.flush()

    if not safe_devices:
        LAST_ERROR = last or "no device survived probe"
        DEVICE = "load-failed"
        return {"ok": False, "error": LAST_ERROR, "device": DEVICE}

    import openvino_genai as ov_genai

    for dev in safe_devices:
        try:
            t0 = time.time()
            PIPE = ov_genai.VLMPipeline(MODEL_PATH, dev)
            DEVICE = dev
            MODEL = MODEL_PATH
            COLD = False
            LAST_ERROR = None
            return {
                "ok": True,
                "device": DEVICE,
                "load_ms": int((time.time() - t0) * 1000),
                "genai_version": GENAI_VERSION,
                "probed": safe_devices,
            }
        except Exception as e:  # noqa: BLE001
            last = f"{dev}: {e}"
            PIPE = None
            continue

    LAST_ERROR = last or "load failed after successful probe"
    DEVICE = "load-failed"
    return {"ok": False, "error": LAST_ERROR, "device": DEVICE}


def offline_generate(req: Dict[str, Any]) -> Dict[str, Any]:
    vision = req.get("vision_summary") or {}
    analysis = (
        "Worker offline/stub: OpenVINO GenAI model not loaded. "
        f"Instrument={vision.get('instrument')}. "
        "Use structured OCR fields; do not invent prices. "
        "Chart tool choice and longer-trade methodology require the local Qwen3-VL model."
    )
    return {
        "id": str(uuid.uuid4()),
        "request_id": req.get("id"),
        "created_at": now(),
        "ok": True,
        "error": "model-not-loaded",
        "analysis": analysis,
        "rationale": "Safe stub so CORE keeps running.",
        "proposed_actions": [
            {"action_type": "wait", "params": {}, "requires_live_auth": False}
        ],
        "confidence": 0.2,
        "load_ms": 0,
        "generate_ms": 1,
        "device": DEVICE,
        "raw_text": analysis,
    }


def generate(req: Dict[str, Any]) -> Dict[str, Any]:
    global COLD, LAST_ERROR
    if PIPE is None:
        return offline_generate(req)

    prompt = req.get("user_prompt") or ""
    context = req.get("task_context") or {}
    vision = req.get("vision_summary") or {}
    image_b64 = req.get("image_b64")
    system = (
        "You are PROJECT X local reasoning module for Capital.com screen control. "
        "Respond with JSON keys: analysis, rationale, proposed_actions, confidence. "
        "proposed_actions items: action_type, params, requires_live_auth. "
        "Never invent missing prices. Distinguish chart Long/Short drawings from broker positions. "
        "You do not own the execution loop."
    )
    user = json.dumps(
        {"prompt": prompt, "context": context, "vision": vision},
        ensure_ascii=False,
    )

    t0 = time.time()
    try:
        # Text-only path when image decode is unavailable; image_b64 optional.
        config = None
        try:
            import openvino_genai as ov_genai

            config = ov_genai.GenerationConfig(max_new_tokens=int(req.get("max_new_tokens") or 512))
        except Exception:  # noqa: BLE001
            config = None

        # Chart vision is required when image_b64 is present.
        # Do NOT silently fall back to text-only "analysis" without seeing the chart.
        require_image = bool(image_b64) or bool((req.get("require_image")))
        pil = None
        if image_b64:
            import base64 as _b64
            import io as _io
            from PIL import Image

            img_bytes = _b64.b64decode(image_b64)
            pil = Image.open(_io.BytesIO(img_bytes)).convert("RGB")

        if require_image and pil is None:
            LAST_ERROR = "chart image required but missing/undecodable"
            return {
                "id": str(uuid.uuid4()),
                "request_id": req.get("id"),
                "created_at": now(),
                "ok": False,
                "error": LAST_ERROR,
                "analysis": "",
                "rationale": "Refusing text-only market analysis without chart image.",
                "proposed_actions": [],
                "confidence": 0.0,
                "load_ms": None,
                "generate_ms": int((time.time() - t0) * 1000),
                "device": DEVICE,
                "raw_text": None,
            }

        if pil is not None:
            # Try several OpenVINO GenAI call shapes; fail hard if none accept the image.
            last_err = None
            out = None
            attempts = [
                {"prompt": f"{system}\n{user}", "image": pil},
                [pil, f"{system}\n{user}"],
                (pil, f"{system}\n{user}"),
            ]
            for payload in attempts:
                try:
                    if config is not None:
                        out = PIPE.generate(payload, config)
                    else:
                        out = PIPE.generate(payload)
                    last_err = None
                    break
                except Exception as e:  # noqa: BLE001
                    last_err = str(e)
                    out = None
            if out is None:
                LAST_ERROR = f"VLM image generate failed: {last_err}"
                return {
                    "id": str(uuid.uuid4()),
                    "request_id": req.get("id"),
                    "created_at": now(),
                    "ok": False,
                    "error": LAST_ERROR,
                    "analysis": "",
                    "rationale": "Chart image could not be passed to Qwen — refusing blind analysis.",
                    "proposed_actions": [],
                    "confidence": 0.0,
                    "load_ms": None,
                    "generate_ms": int((time.time() - t0) * 1000),
                    "device": DEVICE,
                    "raw_text": None,
                }
        else:
            # Text-only is allowed only for non-chart utility prompts (no image attached).
            if config is not None:
                out = PIPE.generate(user, config)
            else:
                out = PIPE.generate(user)
        text = str(out)
        COLD = False
        parsed = try_parse_json(text)
        return {
            "id": str(uuid.uuid4()),
            "request_id": req.get("id"),
            "created_at": now(),
            "ok": True,
            "error": None,
            "analysis": parsed.get("analysis") or text[:2000],
            "rationale": parsed.get("rationale") or "",
            "proposed_actions": parsed.get("proposed_actions")
            or [{"action_type": "wait", "params": {}, "requires_live_auth": False}],
            "confidence": float(parsed.get("confidence") or 0.5),
            "load_ms": None,
            "generate_ms": int((time.time() - t0) * 1000),
            "device": DEVICE,
            "raw_text": text,
        }
    except Exception as e:  # noqa: BLE001
        LAST_ERROR = str(e)
        return {
            "id": str(uuid.uuid4()),
            "request_id": req.get("id"),
            "created_at": now(),
            "ok": False,
            "error": LAST_ERROR,
            "analysis": "",
            "rationale": traceback.format_exc()[-1000:],
            "proposed_actions": [],
            "confidence": 0.0,
            "load_ms": None,
            "generate_ms": int((time.time() - t0) * 1000),
            "device": DEVICE,
            "raw_text": None,
        }


def try_parse_json(text: str) -> Dict[str, Any]:
    text = text.strip()
    if text.startswith("```"):
        text = text.strip("`")
        if text.startswith("json"):
            text = text[4:]
    try:
        start = text.find("{")
        end = text.rfind("}")
        if start >= 0 and end > start:
            return json.loads(text[start : end + 1])
    except Exception:  # noqa: BLE001
        return {}
    return {}


def main() -> int:
    # Immediate ready status for handshake.
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            msg = json.loads(line)
        except json.JSONDecodeError as e:
            reply({"ok": False, "error": f"bad json: {e}"})
            continue
        cmd = msg.get("cmd")
        if cmd == "status":
            reply(status())
        elif cmd == "load":
            reply(load_model(msg.get("model_path") or ""))
        elif cmd == "generate":
            reply(generate(msg.get("request") or {}))
        elif cmd == "shutdown":
            reply({"ok": True})
            return 0
        else:
            reply({"ok": False, "error": f"unknown cmd {cmd}"})
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
