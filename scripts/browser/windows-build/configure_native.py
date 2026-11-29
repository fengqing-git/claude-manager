"""Preserve the failed GN args and select the verified explicit native interpreter."""

import hashlib
import json
import os

from native_args import legacy_manual_args, expected_args
from native_context import context
from prepare_support import atomic_json, preparation_lock
from toolchain_config import extended


def main():
    previous, _, work, source, state, _, guard = context(require_patches=True)
    path = source / "out/CmGateWindows/args.gn"
    if path.read_text() != legacy_manual_args(previous):
        raise ValueError("Preserve an unexpected prior GN configuration")
    with preparation_lock(work.parent):
        guard()
        old = path.read_bytes()
        with (state / "args-before-auto-dispatcher.gn").open("xb") as output:
            output.write(old)
        selected = expected_args(previous).encode()
        temporary = path.with_name("args.auto-dispatcher-new")
        with temporary.open("xb") as output:
            output.write(selected)
        os.replace(temporary, path)
        report = {"before_sha256": hashlib.sha256(old).hexdigest(),
                  "after_sha256": hashlib.sha256(selected).hexdigest(),
                  "original_gn_failure_preserved": True, "upstream_files_changed": False,
                  "wdk_components_installed": False,
                  "script_executable": str(extended(previous))}
        atomic_json(state / "configuration-auto-receipt.json", report)
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
