"""Read the original Windows native evidence without launching any test executable."""

import hashlib
import json
from pathlib import Path
import re
import sys
import traceback
import xml.etree.ElementTree as ET

SOURCE = Path("D:/cmcg-a439552780d64d54/r/target/browser-engine/w/src")
REVISION = "1aa07b638799e59656559ae6c6649d4b197f555e"
RECEIPT = "20261026T003550.157860Z-test.json"
RECEIPT_SHA256 = "8d9dd000e906eb068e2f80456aeec2c2c1527dda68512a4dab4886e9293e41f9"
ARGUMENTS_SHA256 = "5bbb0cc085d9d30487091fa3ffbdab41de8a739c1150f5ce18ad08cd79c86b45"
MODULES = {"core_manifest.py", "core_native.py", "core_revalidation.py"}
TARGETS = {"cm_browser_bootstrap_unittests", "cm_account_fingerprint_unittests", "cm_browser_network_unittests"}


def main():
    here = Path(__file__).resolve().parent
    root = here.parent.parent
    if here.parent.name != "state" or not re.fullmatch(r"revalidation-[0-9a-f]{32}", here.name):
        raise ValueError("Dedicated revalidation fixture directory required")
    sys.path.insert(0, str(root / "tools"))
    from harness_context import budget, digest, ordinary, owned, read_json, record
    checked_root, guard = owned()
    if checked_root != root:
        raise ValueError("Revalidation fixture escaped the owned Rust root")
    ordinary(here)
    result = {"kind": "file_based_windows_consumer_revalidation", "passed": False,
              "new_native_executable_runs": False, "core_runtime_gate": "not_run", "product_gate": "not_passed"}
    try:
        result["space_before"] = budget(guard, root, 4096)
        request = here / "args.json"
        if not 0 < request.stat().st_size <= 16384:
            raise ValueError("Bounded dedicated revalidation arguments required")
        context = read_json(request)
        if (set(context) != {"owner", "run_id", "expected_args_lines", "script_sha256", "modules"} or
                context["owner"] != "claude-manager/windows-revalidation-consumer-v1" or
                context["run_id"] != root.name or digest(Path(__file__)) != context["script_sha256"] or
                set(context["modules"]) != MODULES):
            raise ValueError("Changed dedicated revalidation source or arguments")
        for name, expected in context["modules"].items():
            path = here / name
            ordinary(path)
            if not re.fullmatch(r"[0-9a-f]{64}", expected) or path.stat().st_nlink != 1 or digest(path) != expected:
                raise ValueError("Changed reviewed consumer module")
        sys.path.insert(0, str(here))
        from core_manifest import read_json as native_json, regular_digest
        from core_native import executed_cases
        from core_revalidation import verify
        result["script_sha256"] = digest(Path(__file__))
        result["args_sha256"] = digest(request)
        result["module_sha256"] = context["modules"]
        state = SOURCE.parent / "native-build-win"
        report, checksum = native_json(state / RECEIPT)
        result["native_test_receipt_sha256"] = checksum
        if checksum != RECEIPT_SHA256:
            raise ValueError("Changed explicitly selected native revalidation receipt")
        lines = context["expected_args_lines"]
        if not isinstance(lines, list) or len(lines) != 12 or any(type(line) is not str for line in lines):
            raise ValueError("Exact native gate argument lines required")
        arguments = "\n".join(lines) + "\n"
        argument_hash = hashlib.sha256(arguments.encode()).hexdigest()
        if argument_hash != ARGUMENTS_SHA256 or (SOURCE / "out/CmGateWindows/args.gn").read_text() != arguments:
            raise ValueError("Native gate arguments differ from the reviewed twelve fields")
        patch = regular_digest(state / "patch-receipt.json")[0]
        if (report["source_revision"] != REVISION or report["build_args_sha256"] != argument_hash or
                report["patch_receipt_sha256"] != patch or report["stage"] != "test" or
                report["status"] != "complete" or type(report["returncode"]) is not int or report["returncode"] != 0):
            raise ValueError("Invalid original native execution context")
        rows = []
        for command, row in zip(report["commands"], report["native_tests"], strict=True):
            path = Path(row["file"])
            names, launcher = executed_cases(ET.parse(path).getroot())
            if not launcher or names != row["cases"] or len(names) != row["tests"]:
                raise ValueError("Actual executed native cases differ")
            rows.append({**row, "target": Path(command[0]).stem,
                         "xml_sha256": regular_digest(path, bound=2 * 1024**2)[0]})
        if len(rows) != 3 or {row["target"] for row in rows} != TARGETS:
            raise ValueError("All three dedicated native executables are required")
        verify(SOURCE, state, report, REVISION, patch, argument_hash, rows)
        result.update({"passed": True, "cases": sum(row["tests"] for row in rows),
                       "original_failure_preserved": True})
        return 0
    except Exception as error:
        result["error"] = {"type": type(error).__name__, "frames": [
            {"file": Path(frame.filename).name, "line": frame.lineno}
            for frame in traceback.extract_tb(error.__traceback__)]}
        return 1
    finally:
        print(str(record(root, "revalidation-consumer", result)), flush=True)


if __name__ == "__main__":
    raise SystemExit(main())
