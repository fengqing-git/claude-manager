#!/usr/bin/env python3
"""Console-owner entry point; real browser acceptance always remains separate."""

from __future__ import annotations

import argparse
import json
from pathlib import Path
import re
import sys


def context():
    root = Path(__file__).resolve().parent
    if (sys.platform != "win32" or root.parent != Path("D:/cm-browser-runtime-gate") or
            not re.fullmatch(r"[0-9a-f]{32}", root.name) or
            not Path(sys.executable).resolve().is_relative_to(root / "runtime/python")):
        raise RuntimeError("Only the new owned Windows portable runtime is accepted")
    fields = (root / "gate-config.txt").read_text().splitlines()
    if len(fields) != 5 or fields[0] != "CM_BROWSER_GUI_GATE_V1" or fields[1] != root.name:
        raise RuntimeError("Owned console identity configuration differs")
    return root, fields[2]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    choice = parser.add_mutually_exclusive_group(required=True)
    choice.add_argument("--prerequisites", action="store_true")
    choice.add_argument("--acknowledge-core-diagnostic-only", action="store_true")
    args = parser.parse_args()
    root, sid = context()
    output = root / "state" / ("prerequisites-result.json" if args.prerequisites else "browser-result.json")
    if output.exists():
        raise RuntimeError("Dedicated diagnostic result already exists")
    result = {"passed": False, "product_runtime_gate": "not_passed", "errors": []}
    try:
        if args.prerequisites:
            from prerequisites import run
            result.update(run(root, sid))
        else:
            from browser_diagnostic import run
            result.update(run(root, sid))
    except Exception as error:
        result["passed"] = False
        result["errors"].append({"type": type(error).__name__, "operation": getattr(error, "operation", None),
                                 "native_error": getattr(error, "code", None)})
    finally:
        with output.open("x") as stream:
            json.dump(result, stream, indent=2)
    print(json.dumps({"summary": str(output), "passed": result["passed"], "product_runtime_gate": "not_passed"}), flush=True)
    return 0 if result["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
