#!/usr/bin/env python3
"""Plan first; clone only the verified source agent's exact GN runtime export."""

import argparse
import json
import uuid

from core_source import checksum
from deploy import load_run, quote, remote


def stage(run, receipt_sha, copy):
    if not checksum(receipt_sha):
        raise ValueError("The real source agent's selected receipt SHA-256 is required")
    local, state = load_run(run)
    flag = " --copy-exact-runtime-deps" if copy else ""
    root = state["root"]
    script = ["$root=" + quote(root), "$run=" + quote(run),
        "$marker=Get-Content -Raw -LiteralPath (Join-Path $root '.cm-browser-runtime-gate.json')|ConvertFrom-Json",
        "if($marker.owner -ne 'claude-manager/windows-runtime-gate-v1' -or $marker.run_id -ne $run){throw 'Foreign Core staging root'}",
        "$manifest=Get-Content -Raw -LiteralPath (Join-Path $root 'package-manifest.json')|ConvertFrom-Json",
        "foreach($entry in $manifest.PSObject.Properties){if((Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $root $entry.Name)).Hash.ToLowerInvariant() -ne $entry.Value){throw 'Packaged Core stage module differs'}}",
        "$python=Join-Path $root 'runtime\python\python.exe'",
        "$tool=Join-Path $root 'core_stage.py'",
        "& $python -I -u $tool $root --source-receipt-sha256 " + quote(receipt_sha) + flag,
        "if($LASTEXITCODE -ne 0){exit $LASTEXITCODE}",
    ]
    path = local / ("core-stage-" + ("copy-" if copy else "plan-") + uuid.uuid4().hex + ".json")
    result = remote("\n".join(script), path, timeout=1800 if copy else 300)
    record = json.loads(result)
    print(json.dumps({"record": str(path), "file_count": record["file_count"], "bytes": record["bytes"],
                      "core_copied": record["core_copied"], "product_runtime_gate": "not_passed"}))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run_id")
    parser.add_argument("--source-receipt-sha256", required=True)
    parser.add_argument("--copy-exact-runtime-deps", action="store_true")
    args = parser.parse_args()
    stage(args.run_id, args.source_receipt_sha256, args.copy_exact_runtime_deps)
