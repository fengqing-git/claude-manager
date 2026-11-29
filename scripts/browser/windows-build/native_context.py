"""Validate only the completed owned Windows source tree and its native patch state."""

from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import re
import stat
import subprocess

from archive_workspace import owned_workspace
from pins import source_artifacts, source_pin
from prepare_support import checked_path, child_environment, read_json
from toolchain_config import descriptor, extended
from default_script import configuration
from native_history import read_receipt, sources as patched_sources

REVISION = source_pin()["revision"]
TESTS = {"cm_browser_bootstrap_unittests", "cm_account_fingerprint_unittests",
         "cm_browser_network_unittests", "cm_local_body_unittests", "cm_profile_crypto_unittests"}


def verify_recipes(previous, bundle):
    bundle = checked_path(bundle)
    if bundle.parent != previous / "native-recipes" or not re.fullmatch(r"[a-z0-9-]{1,64}", bundle.name):
        raise ValueError("Recipe bundle is outside the owned snapshot directory")
    marker = read_json(bundle / "recipe-manifest.json")
    if marker.get("owner") != "claude-manager/windows-native-recipes-v1" or marker.get("source_revision") != REVISION:
        raise ValueError("Foreign Windows native recipe snapshot")
    for relative, digest in marker["files"].items():
        path = Path(relative)
        if path.is_absolute() or path.drive or ".." in path.parts:
            raise ValueError("Unsafe native recipe member path")
        if file_hash(bundle / path) != digest:
            raise ValueError("Confirmed native recipe bytes changed")
    return marker


def file_hash(path):
    checked_path(path.parent)
    if not path.exists() and not path.is_symlink():
        return None
    info = path.lstat()
    if (path.is_symlink() or not stat.S_ISREG(info.st_mode) or info.st_nlink != 1
            or getattr(info, "st_file_attributes", 0) & 0x400):
        raise ValueError("Ordinary single-link native source or artifact required")
    return hashlib.sha256(path.read_bytes()).hexdigest()


def git(source, environment, *arguments):
    return subprocess.check_output(["C:/Program Files/Git/cmd/git.exe", "--no-optional-locks", "-C", str(source),
                                    *arguments], env=environment, text=True).strip()


def context(require_patches=False, policy=None):
    previous, root, guard = owned_workspace(policy)
    work = root / "r/target/browser-engine/w"
    source = checked_path(work / "src")
    state = checked_path(work / "native-build-win")
    receipt = read_json(work / "preparation-receipt.json")
    prepared = read_json(root / "prepare-state.json")
    if (not prepared.get("source_prepared") or receipt.get("chromium_revision") != REVISION
            or receipt.get("platform") != "windows-x64"
            or receipt.get("source_lock_sha256") != source_pin()["source_lock_sha256"]
            or receipt.get("stages", {}).get("source", {}).get("status") != "complete"):
        raise ValueError("Complete pinned Windows source preparation is required")
    environment = child_environment(work.parent, work / "depot_tools")
    python_directory = checked_path(source / "third_party/cpython3/host/bin")
    if file_hash(python_directory / "python3.exe") != source_artifacts()["python3_sha256"]:
        raise ValueError("The pinned real Python3 interpreter changed")
    environment["PATH"] = str(python_directory) + os.pathsep + environment.get("PATH", "")
    for name in ("CL", "_CL_", "LINK", "_LINK_", "INCLUDE", "LIB", "LIBPATH", "CC", "CXX", "CFLAGS",
                 "CPPFLAGS", "CXXFLAGS", "LDFLAGS", "SDKROOT", "GTEST_FILTER", "GTEST_OUTPUT", "GTEST_REPEAT",
                 "GTEST_TOTAL_SHARDS", "GTEST_SHARD_INDEX", "vs2026_install"):
        environment.pop(name, None)
    selected = descriptor(previous)
    if read_json(source / "build/win_toolchain.json") != selected:
        raise ValueError("Activate the exact verified private packaged toolchain before building")
    extended(previous)
    vs = "C:/Program Files (x86)/Microsoft Visual Studio/2022/BuildTools"
    for name in ("GOOGLE_API_KEY", "GOOGLE_DEFAULT_CLIENT_ID", "GOOGLE_DEFAULT_CLIENT_SECRET", "GYP_DEFINES", "WDK_DIR"):
        environment.pop(name, None)
    environment.update({"DEPOT_TOOLS_WIN_TOOLCHAIN": "0", "GYP_MSVS_VERSION": "2022",
                        "GYP_MSVS_OVERRIDE_PATH": vs, "vs2022_install": vs,
                        "WINDOWSSDKDIR": selected["win_sdk"]})
    if (git(source, environment, "rev-parse", "HEAD") != REVISION
            or git(source, environment, "config", "--get-all", "remote.origin.url") != "https://chromium.googlesource.com/chromium/src.git"
            or git(source, environment, "rev-parse", "--is-shallow-repository") != "true"):
        raise ValueError("Main Windows checkout differs from its official source pin")
    patch_path = state / "patch-receipt.json"
    expected = {}
    if patch_path.exists():
        patched = read_receipt(patch_path)
        if patched.get("owner") != "claude-manager/windows-native-build-v1" or patched.get("source_revision") != REVISION:
            raise ValueError("Foreign native patch state")
        expected, _ = patched_sources(state, patched)
        if any(file_hash(source / name) != digest for name, digest in expected.items()):
            raise ValueError("Native sources changed outside their preserved patch receipt")
        if require_patches and patched.get("status") != "applied":
            raise ValueError("Reviewed native patches are not fully applied")
    elif require_patches:
        raise ValueError("Reviewed native patch receipt required")
    overlay = configuration(previous, source, state)
    if overlay is not None:
        expected[".gn"] = overlay["after_sha256"]
    modified = git(source, environment, "diff", "--name-only").splitlines()
    if any(name not in expected for name in modified):
        raise ValueError("Unowned tracked source changes were preserved")
    return previous, root, work, source, state, environment, guard


def install_budget(previous, root, budget_root, guard):
    import space_guard

    def combined(requested):
        if Path(requested) != budget_root:
            raise ValueError("Unexpected native build budget root")
        return guard()["task_bytes"]

    space_guard.directory_usage = combined
    from windows_job_guard import configure

    configure(previous, root)
