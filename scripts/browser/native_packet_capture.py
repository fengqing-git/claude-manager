#!/usr/bin/env python3
"""Capture only a live native acceptance process set, after explicit administrator consent.

Invoke with --request /absolute/private/output/capture-request.json to inspect.
Only a separate explicit invocation with --authorize-capture opens the macOS
administrator dialog. Never call this tool automatically from an acceptance test.
"""

import argparse
import base64
import json
import os
from pathlib import Path
import shlex
import subprocess
import sys

from native_packet_capture_root import ROOT_PROGRAM


def functions():
    namespace = {"__name__": "packet_capture_inspection"}
    exec(compile(ROOT_PROGRAM, "<fixed-native-packet-capture>", "exec"), namespace)
    return namespace


def authorization_command(seal):
    capsule = base64.b64encode(json.dumps(seal, separators=(",", ":")).encode()).decode("ascii")
    return shlex.join(["/usr/bin/python3", "-I", "-c", ROOT_PROGRAM, capsule])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--request", type=Path, required=True)
    parser.add_argument("--authorize-capture", action="store_true")
    args = parser.parse_args()
    if sys.platform != "darwin" or os.geteuid() == 0:
        raise ValueError("Invoke as the local test user on macOS; authorization is requested separately")
    api = functions()
    fd, request, seal = api["inspect"](str(args.request))
    os.close(fd)
    if not args.authorize_capture:
        print(json.dumps({"request": str(args.request), "processes": request["processes"],
                          "filter": api["metadata_filter"](request), "duration_limit_seconds": 180,
                          "authorization_requested": False}, indent=2))
        return
    script = 'on run argv\nreturn do shell script (item 1 of argv) with administrator privileges\nend run'
    result = subprocess.run(["/usr/bin/osascript", "-e", script, authorization_command(seal)],
                            capture_output=True, text=True, timeout=900)
    if result.returncode:
        raise RuntimeError("Administrator authorization or the bounded packet capture failed; inspect the private capture metadata")
    print(result.stdout.strip())


if __name__ == "__main__":
    main()
