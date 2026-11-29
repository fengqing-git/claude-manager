"""Freeze the reviewed native helpers without overwriting earlier tool versions."""

import argparse
import base64
import hashlib
import json
import re
import uuid

from deploy import HERE, quote, remote
from pins import source_pin

FILES = ("native_entry.py", "native_args.py", "native_context.py", "native_history.py", "native_run.py", "native_export.py",
         "native_results.py", "toolchain_config.py", "pe_version.py", "configure_native.py", "windows_job_guard.py", "gn_runtime.py", "native_revalidate.py", "default_script.py")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run_id")
    args = parser.parse_args()
    if not re.fullmatch(r"[0-9a-f]{32}", args.run_id):
        raise ValueError("Invalid workspace ID")
    root = "D:\\cm-browser-core-gate\\" + args.run_id
    label = "confirmed-" + uuid.uuid4().hex[:16]
    contents = {name: (HERE / name).read_bytes() for name in FILES}
    marker = {"owner": "claude-manager/windows-native-tools-v1",
              "source_revision": source_pin()["revision"],
              "files": {name: hashlib.sha256(data).hexdigest() for name, data in contents.items()}}
    contents["tool-manifest.json"] = (json.dumps(marker, indent=2) + "\n").encode()
    script = ["$root=" + quote(root),
              "$m=Get-Content -Raw -LiteralPath (Join-Path $root '.cm-browser-core-gate.json')|ConvertFrom-Json",
              "if($m.owner -ne 'claude-manager/windows-core-gate-v1' -or $m.run_id -ne " + quote(args.run_id) + "){throw 'Foreign native tool root'}",
              "$bundle=Join-Path $root " + quote("native-tools\\" + label),
              "if(Test-Path -LiteralPath $bundle){throw 'Preserve existing tools'};$null=[IO.Directory]::CreateDirectory($bundle)"]
    for name, data in contents.items():
        script.append("[IO.File]::WriteAllBytes((Join-Path $bundle " + quote(name) + "),[Convert]::FromBase64String(" +
                      quote(base64.b64encode(data).decode()) + "))")
    script += ["[pscustomobject]@{bundle=$bundle;files=" + str(len(FILES)) + ";manifest_sha256=" +
               quote(hashlib.sha256(contents["tool-manifest.json"]).hexdigest()) + "}|ConvertTo-Json -Compress"]
    print(remote("\n".join(script), HERE / ".build" / args.run_id / (label + "-tools.json"), timeout=60))


if __name__ == "__main__":
    main()
