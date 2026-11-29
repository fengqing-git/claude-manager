"""Copy the built product core's runtime files to a new folder with the manifest the daemon checks."""

from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path, PurePosixPath
import shutil
import stat
import subprocess

from dcheck_guard import require_dchecks_off
from native_args import expected_args
from native_context import context, install_budget
from native_history import sources as patched_sources
from pins import source_pin
from prepare_support import checked_path
from space_guard import GIB, SpacePolicy, add_arguments as add_space_arguments
from fingerprint.package_version import require_algorithm_v2

EXCLUDED_SUFFIXES = {".pdb", ".lib", ".exp", ".ilk", ".TOC", ".ninja", ".stamp", ".d", ".rsp", ".obj"}
EXCLUDED_ROOTS = {"gen", "obj", "initialexe", "toolchain_cfg", "__pycache__", "clang_x64", "pyproto"}
# Chrome's installer services and shortcut launchers: the network rules cover this one program.
ONLY_EXECUTABLE = "chrome.exe"
MANIFEST = "cm-browser-manifest.json"
SANDBOX_READ = ("*S-1-15-2-1:(OI)(CI)(RX)", "*S-1-15-2-2:(OI)(CI)(RX)")
MAX_FILES = 10000
DEVTOOLS_READY = b'{"v":1,"event":"ready","devtools":1}'
LOCAL_SERVICES_READY = b'{"v":1,"event":"ready","devtools":1,"local_services":1}'
PROFILE_CRYPTO_READY = (b'{"v":1,"event":"encryption_ready","profile_crypto":1,'
                        b'"profile_rekey":1,"encryption_version":1,"format":1}')
LAN_ACCESS_PAGE = b'<meta name="cm-lan-access" content="1">'


def count_markers(module, markers):
    """Occurrences of each marker in one Windows image, across read boundaries."""
    info = module.lstat()
    if (not stat.S_ISREG(info.st_mode) or info.st_nlink != 1
            or getattr(info, "st_file_attributes", 0) & 0x400):
        raise ValueError("A built browser control module is required")
    counts, tails = [0] * len(markers), [b""] * len(markers)
    with module.open("rb") as stream:
        if stream.read(2) != b"MZ":
            raise ValueError("The browser control module is not a Windows image")
        while block := stream.read(1024 * 1024):
            for index, marker in enumerate(markers):
                combined = tails[index] + block
                counts[index] += combined.count(marker)
                tails[index] = combined[-(len(marker)-1):]
    return counts


def require_devtools(output):
    counts = count_markers(output / "chrome.dll", (DEVTOOLS_READY, LOCAL_SERVICES_READY))
    if sum(counts) != 1:
        raise ValueError("Rebuild the native private DevTools bridge before packaging")
    return counts[1]


def require_lan_access(output):
    """1 when the image has the local-network page behind lan_off replies; 0 for an older core."""
    count, = count_markers(output / "chrome.dll", (LAN_ACCESS_PAGE,))
    if count > 1:
        raise ValueError("The browser image carries more than one local-network page marker")
    return count


def require_profile_crypto(output):
    """The manifest advertises account keys only for an image with the real handshake."""
    if count_markers(output / "chrome.dll", (PROFILE_CRYPTO_READY,)) != [1]:
        raise ValueError("Rebuild the native account-key handshake before packaging")


def require_reserve(path, policy, needed=0):
    """Refuse a copy that would cross the selected free-space reserve."""
    free = shutil.disk_usage(path).free
    if free - needed <= (policy.headroom_gib + policy.margin_gib) * GIB:
        raise ValueError("The package would cross the reserved free space")
    return free


def selected(entries, is_directory, expand):
    """Runtime dependency lines as output-relative files, without build leftovers or outside paths."""
    result = set()
    for entry in entries:
        name = entry.strip().replace("\\", "/")
        while name.startswith("./"):
            name = name[2:]
        if not name or name.startswith(("../", "/")) or (len(name) > 1 and name[1] == ":"):
            continue
        names = expand(name) if is_directory(name) else [name.rstrip("/")]
        for item in names:
            path = PurePosixPath(item)
            if (not path.parts or path.is_absolute() or ".." in path.parts or ":" in item
                    or "\\" in item or any(ord(character) < 32 for character in item)):
                raise ValueError("Unsafe runtime dependency path")
            if (path.parts[0] in EXCLUDED_ROOTS or path.suffix in EXCLUDED_SUFFIXES
                    or (path.suffix.lower() == ".exe" and item != ONLY_EXECUTABLE)):
                continue
            if any(existing.casefold() == item.casefold() and existing != item for existing in result):
                raise ValueError("Case-colliding runtime dependencies")
            result.add(path.as_posix())
    if "chrome.exe" not in result or "chrome.dll" not in result:
        raise ValueError("The runtime dependencies miss the browser itself")
    if len(result) > MAX_FILES:
        raise ValueError("Too many runtime files")
    return sorted(result)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    add_space_arguments(parser)
    parser.add_argument("--output", type=Path, required=True, help="A new folder; the core goes in its browser subfolder")
    parser.add_argument("--list-only", action="store_true")
    args = parser.parse_args()
    policy = SpacePolicy(budget_gib=args.budget_gib, headroom_gib=args.headroom_gib)
    previous, root, work, source, state, environment, guard = context(require_patches=True, policy=policy)
    install_budget(previous, root, work.parent, guard)
    output = checked_path(source / "out/CmProd")
    if (output / "args.gn").read_text() != expected_args(previous, production=True):
        raise ValueError("Only the product build may be packaged")
    require_dchecks_off(output)
    gn = source / "buildtools/win/gn.exe"
    lines = subprocess.check_output([str(gn), "desc", str(output), "//chrome:chrome", "runtime_deps"],
                                    cwd=source, env=environment, text=True).splitlines()

    def is_directory(name):
        return name.endswith("/") or (output / name).is_dir()

    def expand(name):
        return [path.relative_to(output).as_posix() for path in (output / name).rglob("*") if path.is_file()]

    files = selected(lines, is_directory, expand)
    missing = [name for name in files if not (output / name).is_file()]
    if missing:
        raise ValueError("Listed runtime files are missing: " + ", ".join(missing[:5]))
    total = sum((output / name).stat().st_size for name in files)
    print(json.dumps({"listed": len(lines), "files": len(files), "bytes": total}))
    if args.list_only:
        print("\n".join(files))
        return
    dry_run = subprocess.check_output(
        [str(source / "third_party/ninja/ninja.exe"), "-C", str(output), "-n", "chrome"],
        cwd=source, env=environment, text=True)
    if "ninja: no work to do." not in dry_run.splitlines():
        raise ValueError("Finish building the current browser sources before packaging")
    local_services = require_devtools(output)
    lan_access = require_lan_access(output)
    require_algorithm_v2(output / "chrome.dll", {b"MZ"})
    require_profile_crypto(output)
    core = args.output / "browser"
    if args.output.exists():
        raise ValueError("Package into a new folder")
    if not args.output.is_absolute() or args.output.parent != root:
        raise ValueError("Package directly under the owned root so the budget counts it")
    space_before = guard()
    require_reserve(root, policy, total)
    core.mkdir(parents=True)
    entries = []
    remaining = total
    for name in files:
        target = core / name
        target.parent.mkdir(parents=True, exist_ok=True)
        require_reserve(root, policy, remaining)
        shutil.copyfile(output / name, target)
        remaining -= target.stat().st_size
        digest = hashlib.sha256()
        with target.open("rb") as stream:
            while block := stream.read(1024 * 1024):
                digest.update(block)
        entries.append({"path": name, "size": target.stat().st_size, "sha256": digest.hexdigest()})
    pin = source_pin()
    if require_devtools(core) != local_services or require_lan_access(core) != lan_access:
        raise ValueError("The staged browser capability differs from its built source")
    require_profile_crypto(core)
    require_algorithm_v2(core / "chrome.dll", {b"MZ"})
    manifest = {"version": 1, "platform": "windows-x64", "fingerprint_algorithm": 2, "spawn_broker": 0,
                "network_ipc": 1, "devtools_ipc": 1, "profile_crypto": 1, "profile_rekey": 1,
                "gate_build": False, "chromium_version": pin["version"],
                "source_revision": pin["revision"], "files": entries}
    if local_services:
        manifest["local_services_gate"] = local_services
    if lan_access:
        manifest["lan_access"] = lan_access
    (core / MANIFEST).write_text(json.dumps(manifest, indent=1) + "\n", encoding="utf-8")
    # Chromium's AppContainer sandboxes must read the program; only Program Files grants this by default.
    subprocess.check_call(["icacls", str(core), "/grant", *SANDBOX_READ, "/T", "/C", "/Q"])
    receipt = {"core": str(core), "files": len(entries),
               "manifest_sha256": hashlib.sha256((core / MANIFEST).read_bytes()).hexdigest(),
               "combined_patch_sha256": patched_sources(
                   state, json.loads((state / "patch-receipt.json").read_text()))[1],
               "current_sources_built": True, "ninja_dry_run_chrome": "ninja: no work to do.",
               "runtime_gate": "not_run",
               "profile_crypto": 1, "profile_rekey": 1,
               "space_policy": {"budget_gib": policy.budget_gib,
                                "headroom_gib": policy.headroom_gib, "margin_gib": policy.margin_gib},
               "space_before": space_before, "space_after": guard()}
    receipt["local_services_gate"] = local_services
    if lan_access:
        receipt["lan_access"] = lan_access
    (args.output / "core-package-receipt.json").write_text(json.dumps(receipt, indent=2) + "\n")
    print(json.dumps(receipt))


if __name__ == "__main__":
    main()
