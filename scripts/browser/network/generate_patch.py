#!/usr/bin/env python3
"""Generate and check a pinned native IPC patch without changing Chromium."""

import argparse
import difflib
import hashlib
import json
from pathlib import Path
import re
import subprocess

from patch_edits import INPUTS, PINS, edit_sources


HERE = Path(__file__).resolve().parent


def source_lists() -> tuple[list[str], list[str]]:
    fragment = (HERE / "BUILD.sources.gni").read_text(encoding="utf-8")
    result = []
    for name in ["cm_browser_network_sources", "cm_browser_network_test_sources"]:
        pattern = rf"{name}\s*=\s*\[([^]]+)\]"
        match = re.search(pattern, fragment)
        if not match:
            raise ValueError("Missing native source list")
        entries = re.findall(r'"([^"]+)"', match.group(1))
        if not entries or len(entries) != len(set(entries)) or any(
            not re.fullmatch(r"cm_[a-z_]+\.(cc|h)", entry) for entry in entries
        ):
            raise ValueError("Unsafe or repeated native source name")
        result.append(entries)
    return result[0], result[1]


def create_patch(originals: dict[str, str], revision: str) -> str:
    if revision not in PINS or set(originals) != set(INPUTS):
        raise ValueError("Unsupported Chromium revision or source inventory")
    sources, tests = source_lists()
    edited = edit_sources(originals, sources, tests)
    chunks = []
    for name in INPUTS:
        chunks.extend(difflib.unified_diff(
            originals[name].splitlines(keepends=True),
            edited[name].splitlines(keepends=True),
            fromfile="a/" + name, tofile="b/" + name))
    for name in sources + tests:
        path = HERE / name
        if path.is_symlink() or not path.is_file():
            raise ValueError("Native source is not an ordinary file")
        content = path.read_text(encoding="utf-8")
        chunks.extend(difflib.unified_diff(
            [], content.splitlines(keepends=True), fromfile="/dev/null",
            tofile="b/services/network/" + name))
    return "".join(chunks)


def inspect_source(root: Path) -> tuple[str, dict[str, str]]:
    revision = subprocess.check_output(
        ["git", "--no-optional-locks", "-C", str(root), "rev-parse", "HEAD"],
        text=True).strip()
    if revision not in PINS:
        raise ValueError("Chromium HEAD does not match an approved source pin")
    status = subprocess.check_output(
        ["git", "--no-optional-locks", "-C", str(root), "status", "--porcelain",
         "--untracked-files=no", "--", *INPUTS], text=True)
    if status:
        raise ValueError("Refusing modified Chromium input files")
    originals = {}
    for name in INPUTS:
        path = root / name
        if path.is_symlink() or not path.is_file() or not path.resolve().is_relative_to(root):
            raise ValueError("Unsafe Chromium input path")
        originals[name] = path.read_text(encoding="utf-8")
    return revision, originals


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", required=True, type=Path)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    root = args.source.resolve(strict=True)
    revision, originals = inspect_source(root)
    patch = create_patch(originals, revision)
    subprocess.run(["git", "--no-optional-locks", "-C", str(root),
                    "apply", "--check", "-"], input=patch.encode("utf-8"), check=True)
    if args.output:
        output = args.output.absolute()
        if output.is_symlink() or output.resolve().is_relative_to(root):
            raise ValueError("Patch output must be outside the Chromium source tree")
        with output.open("x", encoding="utf-8", newline="\n") as file:
            file.write(patch)
    print(json.dumps({"source_revision": revision, "applied": False,
                      "git_apply_check": "passed", "cpp_compile": "not_run",
                      "native_runtime": "not_run", "bytes": len(patch.encode()),
                      "sha256": hashlib.sha256(patch.encode()).hexdigest()}, indent=2))


if __name__ == "__main__":
    main()
