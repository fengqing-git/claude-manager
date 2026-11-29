#!/usr/bin/env python3
"""Compile isolated native helpers through VFS; never apply or build Chromium."""
import argparse
import json
import os
from pathlib import Path
import plistlib
import shlex
import subprocess
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[4]
sys.path.insert(0, str(ROOT / "scripts/browser"))
from fingerprint.media.renderer import patch
from fingerprint.media.renderer.baseline import recorded_overlay


def execute(args, directory, name, output, environment=None):
    result = subprocess.run(args, cwd=directory, env=environment, capture_output=True, text=True, timeout=120)
    (output / (name + ".stdout")).write_text(result.stdout)
    (output / (name + ".stderr")).write_text(result.stderr)
    return {"exit_code": result.returncode, "stdout": result.stdout, "stderr": result.stderr}


def compile_flags(source, target):
    command = subprocess.check_output([str(source / "third_party/ninja/ninja"), "-C", str(source / "out/CmGate"),
                                      "-t", "commands", "-s", target], text=True).strip()
    result, skip = [], False
    for argument in shlex.split(command):
        if skip:
            skip = False
        elif argument in {"-MF", "-MT", "-o", "-c"}:
            skip = True
        elif argument not in {"-MMD", "-MD"}:
            result.append(argument)
    return result


def verify(source, output, run_units, skip_syntax=False):
    output.mkdir(parents=True, exist_ok=False)
    out = source / "out/CmGate"
    files = dict(patch.ADDITIONS)
    files["third_party/blink/public/common/fingerprinting/account_media_profile.h"] = HERE.parent / "common/account_media_profile.h"
    originals, complete = recorded_overlay()
    syntax_targets = set(patch.ADDITIONS) | set(patch.PATHS)
    for index, (name, content) in enumerate(complete.items()):
        path = output / ("patched-" + str(index) + Path(name).suffix)
        path.write_text(content)
        files[name] = path
    overlay = output / "overlay.json"
    overlay.write_text(json.dumps({"version": 0, "use-external-names": False, "roots": [
        {"type": "file", "name": str(source / name), "external-contents": str(path)} for name, path in files.items()]}))
    module = compile_flags(source, "obj/third_party/blink/renderer/modules/mediastream/mediastream/media_stream_video_track.o")
    unit = compile_flags(source, "obj/third_party/blink/renderer/platform/cm_account_fingerprint_unittests/account_fingerprint_test.o")
    unit += [item for item in module if item.startswith("-I") and item not in unit]
    extra = ["-DINSIDE_BLINK", "-DBLINK_MODULES_IMPLEMENTATION=1", "-DBLINK_PLATFORM_IMPLEMENTATION=1",
             "-ivfsoverlay", str(overlay)]
    module += extra
    unit += extra
    platform_flags = {
        "media/base/audio_parameters.cc": "obj/media/base/base/audio_parameters.o",
        "media/audio/apple/audio_low_latency_input.cc": "obj/media/audio/audio/audio_low_latency_input.o",
        "media/webrtc/audio_processor.cc": "obj/media/webrtc/webrtc/audio_processor.o"}
    report = {"scope": "isolated helper execution and VFS syntax only", "syntax": [], "compiles": [], "syntax_skipped": skip_syntax}
    for index, (name, path) in enumerate(files.items()):
        if skip_syntax or name not in syntax_targets or not name.endswith(".cc"):
            continue
        flags = unit if name.endswith("_test.cc") else module
        if name in platform_flags:
            flags = compile_flags(source, platform_flags[name]) + extra
        result = execute(flags + ["-fsyntax-only", str(path)], out, "syntax-" + str(index), output)
        report["syntax"].append({"source": name, **result})
        print(json.dumps({"source": name, "exit_code": result["exit_code"], "stderr": result["stderr"][:2500]}), flush=True)
    if run_units and all(item["exit_code"] == 0 for item in report["syntax"]):
        names = ("account_audio_capture", "account_camera_capture", "account_capture_constraints", "account_audio_processing")
        objects = []
        for name in names:
            for suffix in (".cc", "_test.cc"):
                path = HERE / (name + suffix)
                obj = output / (path.stem + ".o")
                result = execute(unit + ["-c", str(path), "-o", str(obj)], out, path.stem, output)
                report["compiles"].append({"source": str(path), **result})
                objects.append(str(obj))
        layout = "third_party/blink/renderer/modules/mediastream/media_stream_audio_processing_layout.cc"
        layout_object = output / "audio_layout.o"
        result = execute(unit + ["-c", str(files[layout]), "-o", str(layout_object)], out, "audio_layout", output)
        report["compiles"].append({"source": layout, **result})
        objects.append(str(layout_object))
        main = HERE.parents[1] / "account_rendering_test_main.cc"
        main_object = output / "test_main.o"
        result = execute(unit + ["-c", str(main), "-o", str(main_object)], out, "main", output)
        report["compiles"].append({"source": str(main), **result})
        objects.append(str(main_object))
        if all(item["exit_code"] == 0 for item in report["compiles"]):
            ninja = (out / "obj/third_party/blink/renderer/platform/cm_account_fingerprint_unittests.ninja").read_text()
            line = next(line for line in ninja.splitlines() if line.startswith("build ./cm_account_fingerprint_unittests: link "))
            inputs = shlex.split(line.split(": link ", 1)[1].split(" | ", 1)[0])
            inputs = [item for item in inputs if not Path(item).name.startswith("account_")
                      and Path(item).name not in {"run_all_unittests.o", "librun_all_unittests.a"}]
            def value(name):
                return shlex.split(next(line.split(" = ", 1)[1] for line in ninja.splitlines() if line.startswith("  " + name + " = ")))
            app = output / "CaptureHelperTests.app/Contents"
            (app / "MacOS").mkdir(parents=True)
            (app / "Resources").mkdir()
            (app / "Resources/icudtl.dat").symlink_to(out / "icudtl.dat")
            (app / "Info.plist").write_bytes(plistlib.dumps({"CFBundleExecutable": "CaptureHelperTests",
                "CFBundleIdentifier": "invalid.cm.offline.capture.helpers", "CFBundlePackageType": "APPL", "CFBundleVersion": "1"}))
            binary = app / "MacOS/CaptureHelperTests"
            libraries = ["./libblink_modules.dylib", "./libblink_core.dylib", "./libblink_platform.dylib", "./libblink_platform_wtf.dylib"]
            link = [unit[0], "-fuse-ld=lld", "--target=arm64-apple-macos", "-nostdlib++", "-isysroot", "sdk/xcode_links/MacOSX27.0.sdk",
                    "-mmacos-version-min=13.0", "-Wl,--strict-auto-link", "-Wl,-rpath," + str(out), "-o", str(binary), *inputs, *objects,
                    *value("libs"), *value("solibs"), *libraries, "obj/third_party/libyuv/libyuv_internal.a",
                    "obj/third_party/libyuv/libyuv_neon.a", "obj/third_party/libyuv/libyuv_sve.a",
                    "-framework", "CoreFoundation", "-framework", "AppKit"]
            report["link"] = execute(link, out, "link", output)
            if report["link"]["exit_code"] == 0:
                environment = dict(os.environ, DYLD_LIBRARY_PATH=str(out))
                report["tests"] = execute([str(binary), "--gtest_filter=AccountAudioCaptureTest.*:AccountCameraCaptureTest.*:AccountCaptureConstraintsTest.*:AccountAudioProcessingTest.*",
                    "--test-launcher-jobs=1", "--single-process-tests"], output, "tests", output, environment)
    (output / "result.json").write_text(json.dumps(report, indent=2))
    print(json.dumps({"output": str(output), "syntax_failed": sum(item["exit_code"] != 0 for item in report["syntax"]),
        "link_exit": report.get("link", {}).get("exit_code"), "test_exit": report.get("tests", {}).get("exit_code")}), flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, default=ROOT / "target/browser-engine/macos-arm64/src")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--run-units", action="store_true")
    parser.add_argument("--skip-syntax", action="store_true", help="Run isolated units only; reports syntax as skipped")
    options = parser.parse_args()
    if options.skip_syntax and not options.run_units:
        parser.error("--skip-syntax requires --run-units")
    verify(options.source.resolve(), options.output.resolve(), options.run_units, options.skip_syntax)
