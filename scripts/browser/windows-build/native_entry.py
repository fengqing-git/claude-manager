"""Run only hash-verified tools from an immutable owned native-tool snapshot."""

import argparse
import hashlib
import json
from pathlib import Path
import re
import runpy
import sys

from prepare_support import checked_path, read_json
from pins import source_pin


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("tool", choices=("configure", "run", "export", "revalidate", "dotfile"))
    args, remaining = parser.parse_known_args()
    bundle = checked_path(Path(__file__).absolute().parent)
    previous = bundle.parent.parent
    if (previous.parent != Path("D:/cm-browser-core-gate") or not re.fullmatch(r"[0-9a-f]{32}", previous.name)
            or bundle.parent.name != "native-tools" or not re.fullmatch(r"confirmed-[0-9a-f]{16}", bundle.name)):
        raise ValueError("Use an owned native tool snapshot")
    owner = read_json(previous / ".cm-browser-core-gate.json")
    if owner.get("owner") != "claude-manager/windows-core-gate-v1" or owner.get("run_id") != previous.name:
        raise ValueError("Foreign native tool root")
    manifest = read_json(bundle / "tool-manifest.json")
    if (manifest.get("owner") != "claude-manager/windows-native-tools-v1"
            or manifest.get("source_revision") != source_pin()["revision"]):
        raise ValueError("Foreign native tool snapshot")
    for name, digest in manifest["files"].items():
        if not re.fullmatch(r"[a-z_]+\.py", name):
            raise ValueError("Unsafe native tool member")
        path = bundle / name
        if (path.is_symlink() or path.lstat().st_file_attributes & 0x400
                or hashlib.sha256(path.read_bytes()).hexdigest() != digest):
            raise ValueError("Native tool snapshot bytes changed")
    selected = {"configure": "configure_native.py", "run": "native_run.py", "export": "native_export.py",
                "revalidate": "native_revalidate.py", "dotfile": "default_script.py"}[args.tool]
    sys.path.insert(0, str(bundle))
    sys.argv = [str(bundle / selected), *remaining]
    runpy.run_path(str(bundle / selected), run_name="__main__")


if __name__ == "__main__":
    main()
