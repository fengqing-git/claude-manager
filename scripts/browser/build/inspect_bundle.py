#!/usr/bin/env python3
"""Inspect a completed native gate bundle without launching a browser."""

import hashlib
import json
import os
import plistlib
import re
import subprocess
from datetime import datetime, timezone
from pathlib import Path

from apply_patches import HERE, SOURCE, STATE, validate
from prepare_support import atomic_json
from run import OUTPUT


def diagnostic_build_enabled(output):
    header = (output / "gen/chrome/common/cm_browser_diagnostic_buildflags.h").read_text()
    value = re.search(r"BUILDFLAG_INTERNAL_CM_BROWSER_DIAGNOSTIC_BUILD\(\)\s+\((0|1|true|false)\)", header)
    shared = (output / "gen/chrome/common/buildflags.h").read_text()
    if not value or not re.search(r"BUILDFLAG_INTERNAL_CM_BROWSER_GATE_BUILD\(\)\s+\((?:0|false)\)", shared):
        raise ValueError("The generated private and shared diagnostic flags are inconsistent")
    return value.group(1) in ("1", "true")


def describe_binary(path, require_executable=True):
    resolved = path.resolve(strict=True)
    if not resolved.is_relative_to(OUTPUT) or not resolved.is_file():
        raise ValueError("A bundle executable leaves the owned build output")
    kind = subprocess.check_output(["/usr/bin/file", "-b", str(resolved)], text=True).strip()
    executable = os.access(resolved, os.X_OK)
    if (require_executable and not executable) or "Mach-O" not in kind or "arm64" not in kind:
        raise ValueError("A gate executable is missing its native arm64 executable form")
    digest = hashlib.sha256()
    with resolved.open("rb") as file:
        while chunk := file.read(1024 * 1024):
            digest.update(chunk)
    return {"path": str(path), "resolved": str(resolved), "kind": kind,
            "bytes": resolved.stat().st_size, "sha256": digest.hexdigest(),
            "executable": executable}


def inspect():
    _, revision, lock_hash = validate()
    reports = sorted(STATE.glob("*-compile.json"), reverse=True)
    complete = None
    for report in reports:
        data = json.loads(report.read_text())
        if "chrome" in data.get("commands", [[]])[0]:
            if data.get("status") != "complete":
                raise ValueError("The latest full Chrome build has not completed")
            complete = report
            break
    if complete is None:
        raise ValueError("No completed full Chrome build receipt exists")
    bundle = OUTPUT / "Chromium.app"
    with (bundle / "Contents/Info.plist").open("rb") as file:
        info = plistlib.load(file)
    expected = json.loads((HERE.parent / "source-lock.json").read_text())["platforms"]["macos-arm64"]["version"]
    if info.get("CFBundleShortVersionString") != expected:
        raise ValueError("The built bundle version differs from the locked source")
    main = describe_binary(bundle / "Contents/MacOS" / info["CFBundleExecutable"])
    framework = (bundle / "Contents/Frameworks/Chromium Framework.framework").resolve(strict=True)
    if not framework.is_relative_to(OUTPUT):
        raise ValueError("The framework leaves the owned output")
    framework_binary = describe_binary(framework / "Chromium Framework", False)
    libraries = [describe_binary(path, False) for path in sorted(OUTPUT.glob("*.dylib"))]
    if not libraries:
        raise ValueError("The component build has no runtime libraries")
    bundled_libraries = [describe_binary(path, False)
                         for path in sorted(framework.rglob("*.dylib"))]
    helpers = []
    for helper in sorted(framework.rglob("*.app")):
        with (helper / "Contents/Info.plist").open("rb") as file:
            metadata = plistlib.load(file)
        executable = metadata.get("CFBundleExecutable")
        if not isinstance(executable, str) or "/" in executable or executable in ("", ".", ".."):
            raise ValueError("A helper has an invalid executable name")
        record = describe_binary(helper / "Contents/MacOS" / executable)
        record["bundle"] = str(helper)
        record["identifier"] = metadata.get("CFBundleIdentifier")
        helpers.append(record)
    if not any("(Renderer)" in item["bundle"] for item in helpers) or not any(
            "(GPU)" in item["bundle"] for item in helpers):
        raise ValueError("Native renderer and GPU helper bundles are required")
    manifest = sorted(
        ({"path": item["path"], "sha256": item["sha256"], "bytes": item["bytes"]}
         for item in [main, framework_binary, *libraries, *bundled_libraries, *helpers]),
        key=lambda item: item["path"])
    manifest_digest = hashlib.sha256(
        json.dumps(manifest, sort_keys=True, separators=(",", ":")).encode()).hexdigest()
    gate = diagnostic_build_enabled(OUTPUT)
    mode = (SOURCE / "chrome/common/cm_browser_mode.cc").read_text()
    mock = ('#if BUILDFLAG(CM_BROWSER_DIAGNOSTIC_BUILD) && BUILDFLAG(IS_MAC)\n'
            '  command->AppendSwitch("use-mock-keychain");\n'
            '  command->AppendSwitch("use-fake-device-for-media-stream");\n#endif') in mode
    if not gate or not mock:
        raise ValueError("The acceptance build must enable private CDP and test-only mock Keychain")
    signature = subprocess.run(["/usr/bin/codesign", "--verify", "--deep", "--strict", str(bundle)],
                               capture_output=True, text=True)
    evidence = {"schema_version": 1, "source_revision": revision, "source_lock_sha256": lock_hash,
                "compile_receipt": str(complete), "bundle": str(bundle),
                "version": expected, "identifier": info.get("CFBundleIdentifier"),
                "main": main, "framework": framework_binary, "helpers": helpers,
                "component_libraries": libraries, "bundled_libraries": bundled_libraries,
                "runtime_manifest": manifest, "runtime_manifest_sha256": manifest_digest,
                "private_cdp_gate_build": gate, "mock_keychain_gate_only": mock,
                "fake_media_gate_only": mock,
                "signature_verification": {"status": "passed" if signature.returncode == 0 else "failed",
                                           "returncode": signature.returncode,
                                           "diagnostic": signature.stderr[:4096]},
                "launch_status": "not_run", "runtime_gate": "not_run",
                "os_network_isolation": "not_verified", "claude_login": "not_run",
                "component_build": True, "keep_component_libraries_in_output": True}
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S.%fZ")
    receipt = STATE / ("bundle-inspection-" + stamp + ".json")
    atomic_json(receipt, evidence)
    print(json.dumps({"receipt": str(receipt), "main": main["path"],
                      "helpers": len(helpers), "version": expected,
                      "component_libraries": len(libraries),
                      "runtime_binaries": len(manifest),
                      "runtime_manifest_sha256": manifest_digest,
                      "private_cdp_gate_build": gate, "mock_keychain_gate_only": mock,
                      "signature_verification": evidence["signature_verification"]["status"],
                      "runtime_gate": "not_run"}))


if __name__ == "__main__":
    inspect()
