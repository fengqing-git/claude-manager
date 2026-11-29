"""Acquire only the locked official Windows SDK NuGet packages into this root."""

from __future__ import annotations

import base64
import argparse
import gzip
import hashlib
import io
import json
import os
from pathlib import Path, PurePosixPath
import shutil
import stat
import sys
import time
import urllib.request
import zipfile

from prepare_support import checked_path, read_json
from space_guard import SpacePolicy, require_space

VERSION = "10.0.28000.2270"
FOLDERS = {"Include", "Lib", "bin", "Redist", "Debuggers", "References", "UnionMetadata", "Licenses"}
RESERVED = {"con", "prn", "aux", "nul", *(f"{prefix}{number}" for prefix in ("com", "lpt")
            for number in [*range(1, 10), "¹", "²", "³"])}


def archive_members(package):
    seen = set()
    total = 0
    for entry in package.infolist():
        text = entry.filename[:-1] if entry.is_dir() else entry.filename
        path = PurePosixPath(text)
        if (not text or entry.orig_filename != entry.filename or path.is_absolute() or str(path) != text
                or any(ord(character) < 32 or ord(character) == 127 or character in '\\:<>"|?*' for character in text)
                or any(part in {"..", "."} or part.endswith((".", " "))
                       or part.split(".", 1)[0].casefold() in RESERVED for part in path.parts)):
            raise ValueError("Unsafe SDK archive member")
        key = text.casefold()
        if key in seen:
            raise ValueError("Duplicate SDK archive member")
        seen.add(key)
        mode = stat.S_IFMT(entry.external_attr >> 16)
        if mode not in (0, stat.S_IFREG, stat.S_IFDIR) or entry.external_attr & 0x400:
            raise ValueError("SDK archive links and special files are refused")
        total += entry.file_size
        if total > 4 * 1024 ** 3 or entry.file_size > 512 * 1024 ** 2 or len(seen) > 100000:
            raise ValueError("SDK archive exceeded its extraction limits")
        yield entry, path


def json_url(url):
    if not url.startswith("https://api.nuget.org/v3/catalog0/data/"):
        raise ValueError("Only the pinned NuGet catalog is allowed")
    limit = 8 * 1024 * 1024
    with urllib.request.urlopen(url, timeout=30) as response:
        raw = response.read(limit + 1)
    if len(raw) > limit:
        raise ValueError("Catalog exceeds its limit")
    if raw.startswith(b"\x1f\x8b"):
        with gzip.GzipFile(fileobj=io.BytesIO(raw)) as compressed:
            raw = compressed.read(limit + 1)
        if len(raw) > limit:
            raise ValueError("Decoded catalog exceeds its limit")
    return json.loads(raw)


def digest_file(path, algorithm="sha256"):
    digest = hashlib.new(algorithm)
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.digest()


def download(root, package, destination, policy):
    catalog = json_url(package["catalog"])
    if catalog.get("packageHashAlgorithm") != "SHA512" or catalog.get("packageHash") != package["sha512"]:
        raise ValueError("Official NuGet catalog differs from the SDK lock")
    name = package["id"]
    url = f"https://api.nuget.org/v3-flatcontainer/{name}/{VERSION}/{name}.{VERSION}.nupkg"
    if not destination.exists():
        total = 0
        last_check = 0
        with urllib.request.urlopen(url, timeout=60) as incoming, destination.open("xb") as output:
            for chunk in iter(lambda: incoming.read(1024 * 1024), b""):
                total += len(chunk)
                if total > package["bytes"]:
                    raise ValueError("SDK package exceeded the locked size")
                output.write(chunk)
                if time.monotonic() - last_check >= 2:
                    require_space(root, policy)
                    last_check = time.monotonic()
    if destination.is_symlink() or destination.stat().st_size != package["bytes"]:
        raise ValueError("SDK package size differs from the lock")
    if base64.b64encode(digest_file(destination, "sha512")).decode() != package["sha512"]:
        raise ValueError("SDK package SHA-512 differs from its official catalog")
    return {"id": name, "url": url, "bytes": package["bytes"],
            "sha512": package["sha512"], "sha256": digest_file(destination).hex(),
            "catalog": package["catalog"]}


def extract(archive, destination, root, policy):
    if destination.exists():
        raise ValueError("SDK package extraction destination already exists")
    destination.mkdir()
    total = 0
    count = 0
    with zipfile.ZipFile(archive) as package:
        for entry, path in archive_members(package):
            total += entry.file_size
            target = destination.joinpath(*path.parts)
            checked_path(target.parent).mkdir(parents=True, exist_ok=True)
            if entry.is_dir():
                target.mkdir(exist_ok=True)
                continue
            with package.open(entry) as incoming, target.open("xb") as output:
                shutil.copyfileobj(incoming, output, length=1024 * 1024)
            count += 1
            if count % 256 == 0:
                require_space(root, policy)
    return {"files": count, "uncompressed_bytes": total}


def merge_sdk(package, sdk, root, policy):
    mappings = []
    for candidate in (package / "c", package):
        if candidate.is_dir():
            mappings += [(folder, sdk / folder.name) for folder in candidate.iterdir()
                         if folder.name in FOLDERS and folder.is_dir()]
    for name in ("um", "ucrt", "ucrt_enclave"):
        fragment = package / "c" / name
        if fragment.is_dir():
            mappings.append((fragment, sdk / "Lib/10.0.28000.0" / name))
    copied = 0
    for folder, destination in mappings:
        for source in folder.rglob("*"):
            if source.is_dir():
                checked_path(source)
                continue
            if source.is_symlink() or getattr(source.lstat(), "st_file_attributes", 0) & 0x400:
                raise ValueError("SDK source link refused")
            target = destination / source.relative_to(folder)
            checked_path(target.parent).mkdir(parents=True, exist_ok=True)
            if target.exists():
                if target.is_symlink() or digest_file(target) != digest_file(source):
                    raise ValueError("Different SDK packages overlap with different content")
            else:
                with source.open("rb") as incoming, target.open("xb") as output:
                    shutil.copyfileobj(incoming, output, length=1024 * 1024)
                copied += 1
                if copied % 256 == 0:
                    require_space(root, policy)
    return copied


def verify_extracted(archive, selected):
    checked_path(selected)
    expected = set()
    total = 0
    with zipfile.ZipFile(archive) as package:
        for entry, relative in archive_members(package):
            path = selected.joinpath(*relative.parts)
            if entry.is_dir():
                checked_path(path)
                continue
            checked_path(path.parent)
            information = path.lstat()
            if not stat.S_ISREG(information.st_mode) or information.st_nlink != 1 or path.is_symlink() or getattr(information, "st_file_attributes", 0) & 0x400:
                raise ValueError("Existing SDK file is not ordinary single-link data")
            with package.open(entry) as incoming:
                digest = hashlib.sha256()
                for chunk in iter(lambda: incoming.read(1024 * 1024), b""):
                    digest.update(chunk)
            if information.st_size != entry.file_size or digest_file(path) != digest.digest():
                raise ValueError("Existing SDK extraction differs from the locked package")
            expected.add(relative.as_posix().casefold())
            total += information.st_size
    actual = set()
    for path in selected.rglob("*"):
        information = path.lstat()
        if path.is_symlink() or getattr(information, "st_file_attributes", 0) & 0x400:
            raise ValueError("Existing SDK extraction contains a link")
        if path.is_dir():
            checked_path(path)
        elif path.is_file():
            actual.add(path.relative_to(selected).as_posix().casefold())
        else:
            raise ValueError("Existing SDK extraction contains a special file")
    if actual != expected:
        raise ValueError("Existing SDK extraction has extra or missing files")
    return {"files": len(expected), "uncompressed_bytes": total, "reverified_from_package": True}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reuse-extracted", action="store_true")
    parser.add_argument("--toolchain-root", type=Path,
                        help="Reverify the SDK of this toolchain root from the short source root package")
    arguments = parser.parse_args()
    state_path = None
    if arguments.toolchain_root is None:
        root = checked_path(Path(__file__).resolve().parent)
        lock_path = root / "sdk-lock.json"
    else:
        import space_guard
        from archive_workspace import combined_usage, workspace_roots
        root, short = workspace_roots()
        if root != checked_path(arguments.toolchain_root) or not arguments.reuse_extracted:
            raise ValueError("Only reverification of the paired toolchain root is supported")
        space_guard.directory_usage = lambda requested: combined_usage(root, short)
        lock_path = Path(__file__).resolve().with_name("sdk-lock.json")
        state_path = short / "sdk-reverify-state.json"
    marker = read_json(root / ".cm-browser-core-gate.json")
    if marker.get("owner") != "claude-manager/windows-core-gate-v1" or marker.get("run_id") != root.name:
        raise ValueError("Foreign SDK workspace")
    lock = read_json(lock_path)
    if lock.get("version") != VERSION:
        raise ValueError("Wrong SDK version")
    state_path = state_path or root / "sdk-state.json"
    policy = SpacePolicy(70, 32, 5)
    require_space(root, policy)
    packages = checked_path(root / "sdk-packages")
    packages.mkdir(exist_ok=True)
    sdk = checked_path(root / "windows-sdk")
    sdk.mkdir(exist_ok=True)
    report = {"version": VERSION, "system_sdk_changed": False, "packages": [],
              "sdk_root": str(sdk), "compiler_smoke": "not_run", "chromium_build": "not_run"}
    state_path.write_text(json.dumps(report, indent=2))
    try:
        for package in lock["packages"]:
            name = package["id"]
            if name not in {"microsoft.windows.sdk.cpp", "microsoft.windows.sdk.cpp.x64", "microsoft.windows.sdk.buildtools"}:
                raise ValueError("Unapproved SDK package")
            archive = packages / (name + ".nupkg")
            receipt = download(root, package, archive, policy)
            selected = packages / name
            receipt["extraction"] = (verify_extracted(archive, selected)
                                     if arguments.reuse_extracted else extract(archive, selected, root, policy))
            receipt["merged_files"] = merge_sdk(selected, sdk, root, policy)
            report["packages"].append(receipt)
            state_path.write_text(json.dumps(report, indent=2))
        expected = [sdk / "Include/10.0.28000.0/shared/sdkddkver.h",
                    sdk / "Lib/10.0.28000.0/um/x64/kernel32.lib",
                    sdk / "Lib/10.0.28000.0/ucrt/x64/ucrt.lib",
                    sdk / "bin/10.0.28000.0/x64/rc.exe"]
        report["required_files"] = {str(path.relative_to(sdk)): path.is_file() for path in expected}
        header = expected[0]
        report["ntddi_win11_br_defined"] = header.is_file() and "NTDDI_WIN11_BR" in header.read_text(errors="strict")
        report["debugger_files"] = [str(path.relative_to(sdk)) for path in sdk.rglob("dbghelp.dll")]
        report["packages_prepared"] = True
        report["compiler_inputs_ready"] = all(report["required_files"].values()) and report["ntddi_win11_br_defined"]
    except BaseException as error:
        report["error_type"] = type(error).__name__
        report["error"] = str(error)[:300]
        raise
    finally:
        report["space"] = require_space(root, policy)
        state_path.write_text(json.dumps(report, indent=2))
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
