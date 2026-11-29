"""Snapshot only the harness and its three path dependencies, then vendor offline."""

from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import stat
import subprocess
import zipfile

HERE = Path(__file__).resolve().parent
REPOSITORY = HERE.parents[2]
ROOT_FILES = ("Cargo.toml", "rust-toolchain.toml", "clippy.toml")
CRATES = ("cm-netstack", "cm-platform", "cm-model")


def sha256(path):
    result = hashlib.sha256()
    with path.open("rb") as stream:
        while block := stream.read(1024 * 1024):
            result.update(block)
    return result.hexdigest()


def source_paths():
    files = [REPOSITORY / name for name in ROOT_FILES]
    for name in ("Cargo.toml", "Cargo.lock", "clippy.toml"):
        files.append(REPOSITORY / "spikes/browser" / name)
    for directory in (REPOSITORY / "spikes/browser/src", REPOSITORY / "spikes/browser/tests",
                      *(REPOSITORY / "crates" / name / "src" for name in CRATES)):
        files.extend(directory.rglob("*.rs"))
    for crate in CRATES:
        for name in ("Cargo.toml", "clippy.toml"):
            path = REPOSITORY / "crates" / crate / name
            if path.exists():
                files.append(path)
    return sorted(files)


def regular(path, bound):
    if path.resolve(strict=True) != path or path.is_symlink():
        raise ValueError("Canonical ordinary snapshot input required")
    info = path.stat()
    if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or info.st_size > bound:
        raise ValueError("Bounded single-link snapshot input required")
    return info


def create(local, run_id=None):
    destination = local / "source"
    destination.mkdir()
    original = {}
    paths = source_paths()
    for path in paths:
        info = regular(path, 1024 * 1024)
        data = path.read_bytes()
        checksum = hashlib.sha256(data).hexdigest()
        if len(data) != info.st_size or sha256(path) != checksum:
            raise ValueError("Harness source changed during snapshot")
        relative = path.relative_to(REPOSITORY)
        target = destination / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        with target.open("xb") as stream:
            stream.write(data)
        original[relative.as_posix()] = checksum
    if paths != source_paths() or any(sha256(REPOSITORY / name) != digest for name, digest in original.items()):
        raise ValueError("Source snapshot changed during collection")
    manifest = local / "source-inputs.json"
    with manifest.open("x") as stream:
        json.dump(original, stream, indent=2)
    environment = dict(os.environ)
    environment["CARGO_TARGET_DIR"] = str(local / "metadata-target")
    command = ["cargo", "vendor", "--offline", "--locked", "--manifest-path",
               str(destination / "spikes/browser/Cargo.toml"), str(destination / "vendor")]
    with (local / "vendor.stdout").open("x") as stdout, (local / "vendor.stderr").open("x") as stderr:
        result = subprocess.run(command, cwd=destination, env=environment, stdout=stdout, stderr=stderr,
                                timeout=300, check=False)
    if result.returncode:
        raise RuntimeError("Offline Cargo vendor failed; its private logs are retained")
    if any(sha256(destination / name) != digest for name, digest in original.items()):
        raise ValueError("Cargo modified a snapshotted source or lockfile")
    if paths != source_paths() or any(sha256(REPOSITORY / name) != digest for name, digest in original.items()):
        raise ValueError("Source changed while vendoring; take a new snapshot")
    configuration = destination / ".cargo/config.toml"
    configuration.parent.mkdir()
    configuration.write_text('[source.crates-io]\nreplace-with = "vendored-sources"\n\n'
                             '[source.vendored-sources]\ndirectory = "vendor"\n\n[net]\noffline = true\n')
    rows, total = [], 0
    for path in sorted(destination.rglob("*")):
        if path.is_dir() and not path.is_symlink():
            continue
        info = regular(path, 256 * 1024 * 1024)
        relative = path.relative_to(destination).as_posix()
        if relative not in original and not relative.startswith("vendor/") and relative != ".cargo/config.toml":
            raise ValueError("Unexpected generated snapshot file")
        total += info.st_size
        rows.append({"path": relative, "bytes": info.st_size, "sha256": sha256(path),
                     "role": "source" if relative in original else "vendor" if relative.startswith("vendor/") else "generated"})
        if len(rows) > 30000 or total > 1024**3:
            raise ValueError("Offline source/vendor snapshot exceeds its bound")
    record = {"owner": "claude-manager/windows-rust-harness-payload-v1", "run_id": run_id or local.name,
              "source_file_count": len(original), "file_count": len(rows), "bytes": total, "files": rows}
    payload_manifest = local / "payload-manifest.json"
    payload_manifest.write_text(json.dumps(record, indent=2))
    archive = local / "source.zip"
    with zipfile.ZipFile(archive, "x", compression=zipfile.ZIP_DEFLATED, compresslevel=3,
                         strict_timestamps=False) as output:
        for row in rows:
            output.write(destination / row["path"], row["path"])
    return {"source_file_count": len(original), "file_count": len(rows), "unpacked_bytes": total,
            "zip_bytes": archive.stat().st_size, "zip_sha256": sha256(archive),
            "payload_manifest_sha256": sha256(payload_manifest)}
