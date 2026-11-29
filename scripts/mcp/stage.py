#!/usr/bin/env python3
"""Stage the fixed official Node/MCP release and CM's private transport adapter."""

import argparse
import json
import os
from pathlib import Path
import shutil
import stat
import subprocess
import sys
import tempfile
import uuid

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import vendor

LOCK = HERE / "chrome-devtools-lock.json"
RUNTIME = HERE / "runtime"
REPO = HERE.parent.parent
GENERATOR = "claude-manager-chrome-devtools-v1"
RUNTIME_MODULES = {"cm-entry.mjs", "cm-files.mjs", "cm-browser-manager.mjs",
                   "cm-network-guard.mjs", "cm-transport.mjs", "cm-local-services.mjs",
                   "cm-local-service-tools.mjs"}


def load_lock():
    return json.loads(LOCK.read_text(encoding="utf-8"))


def sources(lock, platform):
    return {"generator": GENERATOR, "node": lock["node"][platform], "package": lock["package"]}


def inventory(folder):
    members = []
    seen = set()
    for path in sorted(folder.rglob("*")):
        info = path.lstat()
        if stat.S_ISLNK(info.st_mode) or getattr(info, "st_file_attributes", 0) & 0x400:
            raise ValueError("runtime contains a link")
        if stat.S_ISDIR(info.st_mode):
            continue
        name = path.relative_to(folder).as_posix()
        vendor.relative(name)
        vendor.regular(path)
        if name.lower() in seen:
            raise ValueError("runtime has case-colliding files")
        seen.add(name.lower())
        if name == "manifest.json":
            continue
        digest = vendor.digest(path)
        after = path.stat()
        if (info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns, info.st_ctime_ns) != (
                after.st_dev, after.st_ino, after.st_size, after.st_mtime_ns, after.st_ctime_ns):
            raise ValueError("runtime changed during inventory")
        members.append({"path": name, "size": info.st_size, "sha256": digest})
    if not 1 <= len(members) <= 4096:
        raise ValueError("invalid runtime inventory length")
    return members


def licenses(folder, lock):
    node = (folder / "LICENSE.node.txt").read_text(encoding="utf-8")
    license_text = (folder / "package/LICENSE").read_text(encoding="utf-8")
    notices = folder / "package/build/src/third_party/THIRD_PARTY_NOTICES"
    package = json.loads((folder / "package/package.json").read_text(encoding="utf-8"))
    if ("Permission is hereby granted, free of charge" not in node
            or "Apache License" not in license_text or "Version 2.0" not in license_text
            or not notices.is_file() or notices.stat().st_size == 0):
        raise ValueError("upstream license or third-party notices are missing")
    if (package.get("name") != lock["package"]["name"]
            or package.get("version") != lock["package"]["version"]
            or package.get("license") != lock["package"]["license"]
            or package.get("dependencies", {})):
        raise ValueError("MCP package identity, license or dependency drift")


def write_manifest(folder, manifest):
    data = (json.dumps(manifest, sort_keys=True, indent=2) + "\n").encode()
    fd, temporary = tempfile.mkstemp(prefix=".manifest-", dir=folder)
    try:
        with os.fdopen(fd, "wb") as output:
            output.write(data)
        os.replace(temporary, folder / "manifest.json")
    finally:
        Path(temporary).unlink(missing_ok=True)


def verify(folder, lock=None, signed_node=False):
    lock = lock or load_lock()
    if folder.is_symlink() or not folder.is_dir():
        raise ValueError("runtime must be a real directory")
    manifest_path = folder / "manifest.json"
    vendor.regular(manifest_path)
    if manifest_path.stat().st_size > 1024 * 1024:
        raise ValueError("runtime manifest exceeds size limit")
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    platform = manifest.get("platform")
    if (set(manifest) != {"v", "platform", "node_version", "package_version", "files", "source_metadata"}
            or type(manifest.get("v")) is not int or manifest["v"] != 1
            or platform not in lock["node"] or manifest.get("node_version") != lock["node_version"]
            or manifest.get("package_version") != lock["package"]["version"]
            or manifest.get("source_metadata") != sources(lock, platform)):
        raise ValueError("runtime manifest identity does not match pins")
    program = "node.exe" if platform == "windows-x64" else "node"
    actual = inventory(folder)
    declared = manifest.get("files")
    if not isinstance(declared, list):
        raise ValueError("invalid runtime file inventory")
    if signed_node:
        if platform != "macos-arm64":
            raise ValueError("only the macOS Node signature may change")
        compare = lambda files: [item for item in files if item.get("path") != program]
        if (compare(actual) != compare(declared)
                or sum(item.get("path") == program for item in declared) != 1):
            raise ValueError("a file other than Node changed while signing")
    elif actual != declared:
        raise ValueError("runtime inventory differs in files, size or SHA-256")
    required = RUNTIME_MODULES | {program, "LICENSE.node.txt", "package/package.json",
                "package/LICENSE", "package/build/src/index.js",
                "package/build/src/third_party/THIRD_PARTY_NOTICES"}
    if not required <= {item["path"] for item in actual}:
        raise ValueError("runtime misses a required program, adapter or license")
    vendor.architecture(folder / program, platform)
    if platform == "macos-arm64" and not (folder / program).stat().st_mode & 0o111:
        raise ValueError("the bundled Node program is not executable")
    licenses(folder, lock)
    return manifest


def stage(platform, output, cache, offline=False):
    lock = load_lock()
    if platform not in lock["node"]:
        raise ValueError("unsupported MCP platform")
    output = output.absolute()
    if output.is_symlink():
        raise ValueError("stage output may not be a link")
    if output.exists():
        verify(output, lock)
    output.parent.mkdir(parents=True, exist_ok=True)
    node = vendor.download(lock["node"][platform], cache, offline)
    package = vendor.download(lock["package"], cache, offline)
    temporary = Path(tempfile.mkdtemp(prefix=".chrome-devtools-", dir=output.parent))
    previous = None
    try:
        vendor.extract_node(node, temporary, lock["node"][platform], platform)
        vendor.extract_package(package, temporary / "package", lock["package"])
        modules = sorted(RUNTIME.glob("*.mjs"))
        if not modules or not (RUNTIME / "cm-entry.mjs").is_file():
            raise ValueError("the CM private transport adapter is not present")
        for module in modules:
            vendor.regular(module)
            shutil.copyfile(module, temporary / module.name)
            (temporary / module.name).chmod(0o644)
        manifest = {"v": 1, "platform": platform, "node_version": lock["node_version"],
                    "package_version": lock["package"]["version"], "files": inventory(temporary),
                    "source_metadata": sources(lock, platform)}
        write_manifest(temporary, manifest)
        verify(temporary, lock)
        if output.exists():
            verify(output, lock)
            previous = output.with_name(".chrome-devtools-previous-" + uuid.uuid4().hex)
            output.rename(previous)
        try:
            temporary.rename(output)
        except BaseException:
            if previous is not None:
                previous.rename(output)
                previous = None
            raise
        return manifest
    finally:
        if temporary.exists():
            shutil.rmtree(temporary)
        if previous is not None:
            shutil.rmtree(previous)


def refresh_signed_node(folder):
    manifest = verify(folder, signed_node=True)
    subprocess.run(["/usr/bin/codesign", "--verify", "--strict", str(folder / "node")],
                   check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    manifest["files"] = inventory(folder)
    write_manifest(folder, manifest)
    return verify(folder)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    sub.add_parser("check-upstream")
    make = sub.add_parser("stage")
    make.add_argument("--platform", choices=("macos-arm64", "windows-x64"), required=True)
    make.add_argument("--output", type=Path, required=True)
    make.add_argument("--cache", type=Path, default=REPO / "target/mcp-vendor-cache")
    make.add_argument("--offline", action="store_true")
    for command in ["verify", "refresh-signed-node"]:
        sub.add_parser(command).add_argument("folder", type=Path)
    args = parser.parse_args()
    if args.command == "check-upstream":
        vendor.check_metadata(load_lock())
        print("Official Node SHASUMS and npm metadata match the lock.")
        return
    if args.command == "stage":
        manifest = stage(args.platform, args.output, args.cache, args.offline)
    elif args.command == "verify":
        manifest = verify(args.folder)
    else:
        manifest = refresh_signed_node(args.folder)
    print(json.dumps({"platform": manifest["platform"], "node_version": manifest["node_version"],
                      "package_version": manifest["package_version"], "files": len(manifest["files"])}))


if __name__ == "__main__":
    main()
