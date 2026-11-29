"""Read the true GN overlay and its active build binding without admitting Core."""

import json
from pathlib import Path
import re
import sys

SOURCE = Path("D:/cmcg-a439552780d64d54/r/target/browser-engine/w/src")
STATE = SOURCE.parent / "native-build-win"
OVERLAY_SHA256 = "6701ae52c405b901025e291d8bf6b16b95d3b7f81bd8cfabfa138dabbd8e60cc"
COMPILE = "20261026T031725.797778Z-compile.json"


def main():
    directory = Path(__file__).resolve().parent
    if directory.parent.name != "state" or not re.fullmatch(r"gn-consumer-[0-9a-f]{32}", directory.name):
        raise ValueError("An exact owned GN consumer directory is required")
    root = directory.parent.parent
    sys.path.insert(0, str(root / "tools"))
    from harness_context import architecture, budget, digest, ordinary, owned, read_json, record
    checked, guard = owned()
    if checked != root:
        raise ValueError("Foreign GN consumer root")
    ordinary(directory)
    manifest = read_json(directory / "consumer-manifest.json")
    if set(manifest) != {"core_manifest.py", "core_gn.py", "gn_configuration_check.py"}:
        raise ValueError("Exactly three GN consumer sources are required")
    for name, expected in manifest.items():
        path = directory / name
        ordinary(path)
        if digest(path) != expected or path.stat().st_nlink != 1:
            raise ValueError("Immutable GN consumer source changed")
    sys.path.insert(0, str(directory))
    from core_gn import verify
    from core_manifest import read_json as read_strict
    result = {"kind": "windows_gn_configuration_consumer_only_v1", "passed": False,
              "input_kind": "actual_overlay_and_active_compile_not_runtime_export", "core_runtime_gate": "not_run",
              "product_runtime_gate": "not_passed", "new_executable_runs": False}
    try:
        result["architecture"] = architecture()
        result["space_before"] = budget(guard, root, 1024**2, reserve=64 * 1024**2)
        overlay, overlay_sha = read_strict(STATE / "gn-default-script.json")
        if overlay_sha != OVERLAY_SHA256:
            raise ValueError("The explicitly selected actual overlay receipt changed")
        compiled, compile_sha = read_strict(STATE / COMPILE)
        result["compile_status_observed"] = compiled.get("status")
        result["compile_receipt_sha256"] = compile_sha
        report = {"source_revision": compiled["source_revision"], "dotfile_configuration": str(STATE / "gn-default-script.json"),
                  "dotfile_configuration_sha256": overlay_sha, "dotfile_configuration_scope": overlay["scope"],
                  "dotfile_sha256": overlay["after_sha256"], "script_executable": overlay["dispatcher"],
                  "script_executable_sha256": overlay["dispatcher_sha256"]}
        result["configuration"] = verify(report, compiled, SOURCE, STATE)
        result["runtime_export_present"] = (STATE / "runtime-receipt.json").exists()
        result.update({"passed": True, "consumer_manifest_sha256": digest(directory / "consumer-manifest.json"),
                       "space_after": guard()})
        return 0
    except Exception as error:
        result["error_type"] = type(error).__name__
        return 1
    finally:
        print(str(record(root, "gn-configuration-consumer", result)), flush=True)


if __name__ == "__main__":
    raise SystemExit(main())
