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

import json
import os
import sys
import time
import traceback
import uuid
from datetime import datetime, timezone
from typing import Any, Dict, Optional

MODEL = None
PIPE = None
DEVICE = "uninitialized"
MODEL_PATH: Optional[str] = None
LAST_ERROR: Optional[str] = None
COLD = True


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
    }


def try_import_openvino():
    try:
        import openvino_genai  # noqa: F401
        return True
    except Exception:
        return False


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
        LAST_ERROR = "openvino_genai not installed"
        DEVICE = "deps-missing"
        return {"ok": False, "error": LAST_ERROR, "device": DEVICE}

    devices = []
    if prefer_gpu:
        devices.extend(["GPU", "GPU.0"])
    if allow_cpu:
        devices.append("CPU")

    import openvino_genai as ov_genai

    last = None
    for dev in devices:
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
            }
        except Exception as e:  # noqa: BLE001
            last = f"{dev}: {e}"
            continue

    LAST_ERROR = last or "load failed"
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
