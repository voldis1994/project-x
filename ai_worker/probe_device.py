#!/usr/bin/env python3
"""Probe one OpenVINO GenAI device in an isolated process.

Windows native access violations (0xC0000005) are not catchable in-process.
This helper is spawned by worker.py so a bad GPU/NPU/plugin cannot kill the RPC worker.
"""
from __future__ import annotations

import json
import sys


def main() -> int:
    if len(sys.argv) < 3:
        print(json.dumps({"ok": False, "error": "usage: probe_device.py <model_path> <device>"}))
        return 2
    model_path = sys.argv[1]
    device = sys.argv[2]
    try:
        import openvino_genai as ov_genai

        pipe = ov_genai.VLMPipeline(model_path, device)
        # Touch a cheap property / str so construction fully settles.
        _ = str(type(pipe))
        print(json.dumps({"ok": True, "device": device}))
        return 0
    except Exception as e:  # noqa: BLE001
        print(json.dumps({"ok": False, "device": device, "error": str(e)}))
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
