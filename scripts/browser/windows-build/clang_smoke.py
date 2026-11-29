"""Probe the downloaded pinned Chromium Clang against existing MSVC and the isolated SDK."""

from __future__ import annotations

import hashlib
import json
from pathlib import Path
import subprocess

from prepare_support import checked_path, read_json
from sdk_smoke_v2 import run


def main():
    previous = checked_path(Path(__file__).resolve().parent)
    marker = read_json(previous / ".cm-browser-core-gate.json")
    if marker.get("owner") != "claude-manager/windows-core-gate-v1" or marker.get("run_id") != previous.name:
        raise ValueError("Foreign Clang smoke workspace")
    root = checked_path(Path("D:/cmcg-" + previous.name[:16]))
    short = read_json(root / ".cm-browser-core-gate.json")
    if short.get("source_run_id") != previous.name or short.get("owner") != marker["owner"]:
        raise ValueError("Foreign Clang source workspace")
    llvm = root / "r/target/browser-engine/w/src/third_party/llvm-build/Release+Asserts"
    compiler = llvm / "bin/clang-cl.exe"
    checked_path(compiler.parent)
    if compiler.is_symlink() or not compiler.is_file():
        raise ValueError("Ordinary pinned Clang compiler required")
    stamp = llvm / "cr_build_revision"
    if stamp.is_symlink() or stamp.stat().st_size > 128 or stamp.read_text().strip() != "llvmorg-24-init-7747-g62397f8b-67":
        raise ValueError("Pinned Windows Clang installation stamp differs")
    version = subprocess.check_output([str(compiler), "--version"], text=True, timeout=30)
    if "clang version 24." not in version or "x86_64-pc-windows-msvc" not in version:
        raise ValueError("Unexpected Clang version or target")
    record = {"stamp": stamp.read_text().strip(), "version": version,
              "compiler_sha256_observed": hashlib.sha256(compiler.read_bytes()).hexdigest(),
              "scope": "compiler_sdk_smoke_only", "chromium_gn": "not_run",
              "chromium_native_tests": "not_run", "runtime_gate": "not_run"}
    (previous / "clang-provenance.json").write_text(json.dumps(record, indent=2))
    return run(compiler, "sdk-clang-smoke", "clang_smoke.cpp")


if __name__ == "__main__":
    raise SystemExit(main())
