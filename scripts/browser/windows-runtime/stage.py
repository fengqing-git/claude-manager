#!/usr/bin/env python3
"""Dispatch approved physical Python staging into one registered runtime root."""

import base64
import hashlib
import uuid

from deploy import BUILD_ROOT, HERE, load_run, quote, remote


def main(run):
    local, state = load_run(run)
    source = (HERE / "stage_python.py").read_bytes()
    script = ["$root=" + quote(state["root"]),
              "$path=Join-Path $root 'stage_python.py'",
              "if(Test-Path -LiteralPath $path){throw 'Staging recipe already exists'}",
              "[IO.File]::WriteAllBytes($path,[Convert]::FromBase64String(" + quote(base64.b64encode(source).decode()) + "))",
              "if((Get-FileHash -Algorithm SHA256 -LiteralPath $path).Hash.ToLowerInvariant() -ne " + quote(hashlib.sha256(source).hexdigest()) + "){throw 'Staging recipe changed'}",
              "$python=" + quote(BUILD_ROOT + r"\runtime\python\python.exe"),
              "& $python -I -u $path $root", "exit $LASTEXITCODE"]
    remote("\n".join(script), local / ("python-stage-" + uuid.uuid4().hex + ".json"), timeout=180)


if __name__ == "__main__":
    import argparse
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run_id")
    main(parser.parse_args().run_id)
