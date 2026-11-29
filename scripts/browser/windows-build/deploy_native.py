"""Snapshot all freshly confirmed native recipes byte-for-byte after Windows source preparation."""

from __future__ import annotations

import argparse
import base64
import hashlib
import json
from pathlib import Path
import re
import uuid

from deploy import HERE, REPOSITORY, quote, remote
from pins import source_pin


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run_id")
    args = parser.parse_args()
    if not re.fullmatch(r"[0-9a-f]{32}", args.run_id):
        raise ValueError("Invalid workspace ID")
    previous = "D:\\cm-browser-core-gate\\" + args.run_id
    root = "D:\\cmcg-" + args.run_id[:16]
    label = "confirmed-" + uuid.uuid4().hex[:16]
    revision = source_pin()["revision"]
    files = {"source-lock.json": (REPOSITORY / "scripts/browser/source-lock.json").read_bytes()}
    for group in ("network", "fingerprint", "bootstrap"):
        for path in sorted((REPOSITORY / "scripts/browser" / group).iterdir()):
            if not path.is_file() or path.is_symlink() or path.suffix not in {".py", ".cc", ".h", ".gni", ".md"}:
                continue
            data = path.read_bytes()
            if data != path.read_bytes():
                raise ValueError("Native recipe changed during snapshot")
            files[group + "/" + path.name] = data
    required = files.get("bootstrap/patch_edits.py", b"")
    if b'mincore.lib' not in required or b'kernelbase.lib' in required or "bootstrap/cm_browser_debug_pipe_test.cc" not in files:
        raise ValueError("The confirmed Windows bootstrap/library correction is missing")
    marker = {"owner": "claude-manager/windows-native-recipes-v1",
              "source_revision": revision,
              "files": {name: hashlib.sha256(value).hexdigest() for name, value in files.items()}}
    files["recipe-manifest.json"] = (json.dumps(marker, indent=2) + "\n").encode()
    script = ["$old=" + quote(previous), "$root=" + quote(root),
        "$state=Get-Content -Raw -LiteralPath (Join-Path $root 'prepare-state.json')|ConvertFrom-Json",
        "if(!$state.source_prepared -or $state.source_revision -ne " + quote(revision) + "){throw 'Complete pinned Windows sources before recipe deployment'}",
        "$bundle=Join-Path $old " + quote("native-recipes\\" + label),
        "if(Test-Path -LiteralPath $bundle){throw 'Preserve existing recipe bundle'}",
        "$null=[IO.Directory]::CreateDirectory($bundle)",
    ]
    for name, data in files.items():
        encoded = base64.b64encode(data).decode()
        script += ["$p=Join-Path $bundle " + quote(name), "$null=[IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($p))",
                   "[IO.File]::WriteAllBytes($p,[Convert]::FromBase64String(" + quote(encoded) + "))"]
    script += ["[pscustomobject]@{bundle=$bundle;files=" + str(len(marker["files"])) + ";"
               "source_revision=" + quote(revision) + ";bootstrap_windows_tests_included=$true;library='mincore.lib'}|ConvertTo-Json -Compress"]
    output = HERE / ".build" / args.run_id / (label + ".json")
    print(remote("\n".join(script), output, timeout=180).strip())
    output.with_suffix(".manifest.json").write_text(json.dumps(marker, indent=2) + "\n")


if __name__ == "__main__":
    main()
