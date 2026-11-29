"""Administrator-side exact Core WFP preparation and cleanup; never launches Core."""

from pathlib import Path
import argparse
import json
import sys

from core_manifest import ordinary, read_json
from core_wfp import CoreFirewall
from core_wfp_plan import runtime_path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("prepare", "cleanup", "status"))
    parser.add_argument("--controller-directory", required=True)
    parser.add_argument("--controller-sha256", required=True)
    parser.add_argument("--source-receipt-sha256", required=True)
    arguments = parser.parse_args()
    root = Path(__file__).resolve().parent
    if sys.platform != "win32" or str(root) != str(runtime_path(str(root))):
        raise ValueError("The staged owned Windows runtime is required")
    ordinary(root, root)
    marker, _ = read_json(root / ".cm-browser-runtime-gate.json", bound=4096)
    if marker != {"owner": "claude-manager/windows-runtime-gate-v1", "run_id": root.name}:
        raise ValueError("Foreign protected Core runtime")
    firewall = CoreFirewall(arguments.controller_directory, arguments.controller_sha256)
    result = {"kind": "protected_core_controller_v1", "action": arguments.action,
              "runtime": str(root), "core_launched": False, "product_gate": "not_passed"}
    try:
        if arguments.action == "prepare":
            firewall.prepare(root, arguments.source_receipt_sha256)
            try:
                result["installed"] = firewall.install(abrupt_controller_exit=True)
                result["admission"] = firewall.export_readonly_admission(root)
            except BaseException:
                firewall.remove()
                raise
        else:
            plan, _ = read_json(firewall.directory / "core-wfp.json")
            if (plan["runtime_root"] != str(root) or
                    plan["source_receipt_sha256"] != arguments.source_receipt_sha256):
                raise ValueError("Cleanup scope differs from the selected Core source")
            result["status"] = firewall.remove() if arguments.action == "cleanup" else firewall.call("status-blocked")
        result["passed"] = True
    finally:
        result["controller"] = firewall.report
        print(json.dumps(result), flush=True)


if __name__ == "__main__":
    main()
