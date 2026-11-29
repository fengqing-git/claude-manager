"""Render a confirmed platform recipe as LF bytes, avoiding Windows text-mode patch translation."""

from __future__ import annotations

import argparse
import hashlib
import importlib.util
import json
from pathlib import Path
import sys

from native_context import context, verify_recipes


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--group", choices=("network", "fingerprint", "bootstrap"), required=True)
    parser.add_argument("--recipes", type=Path, required=True)
    parser.add_argument("--source", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    previous, _, _, source, state, _, _ = context()
    if args.source != source or args.output.parent != state / "patches":
        raise ValueError("Patch generation paths differ from the owned native gate")
    verify_recipes(previous, args.recipes)
    group = args.recipes / args.group
    script = group / "generate_patch.py"
    if script.is_symlink() or not script.is_file():
        raise ValueError("Ordinary confirmed patch recipe required")
    sys.path.insert(0, str(group))
    specification = importlib.util.spec_from_file_location("confirmed_windows_recipe", script)
    module = importlib.util.module_from_spec(specification)
    specification.loader.exec_module(module)
    if args.group == "network":
        revision, originals = module.inspect_source(args.source)
        patch = module.create_patch(originals, revision)
    else:
        patch, _ = module.generate(args.source, "windows-x64")
    data = patch.encode("utf-8")
    with args.output.open("xb") as output:
        output.write(data)
    print(json.dumps({"group": args.group, "bytes": len(data), "sha256": hashlib.sha256(data).hexdigest(),
                      "windows_text_translation_used": False, "build_status": "not_run"}))


if __name__ == "__main__":
    main()
