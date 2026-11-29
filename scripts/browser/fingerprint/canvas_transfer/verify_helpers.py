#!/usr/bin/env python3
"""Check owned Canvas export helpers through VFS; never apply or launch Core."""
import argparse
import json
import os
from pathlib import Path
import plistlib
import shlex
import sys
HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
sys.path.insert(0, str(ROOT / "scripts/browser"))
from fingerprint.canvas_transfer import patch
from fingerprint.canvas_transfer.baseline import recorded_overlay
from fingerprint.media.renderer.verify_helpers import compile_flags, execute


def verify(source, output):
    output.mkdir(parents=True, exist_ok=False)
    out = source / "out/CmGate"
    files = {}
    for index, (name, text) in enumerate(recorded_overlay()[1].items()):
        path = output / (str(index) + Path(name).suffix)
        path.write_text(text)
        files[name] = path
    overlay = output / "overlay.json"
    overlay.write_text(json.dumps({"version": 0, "use-external-names": False, "roots": [
        {"type": "file", "name": str(source / name), "external-contents": str(path)} for name, path in files.items()]}))
    suffix = ["-ivfsoverlay", str(overlay)]
    platform = compile_flags(source, "obj/third_party/blink/renderer/platform/platform/image_data_buffer.o") + suffix
    module = compile_flags(source, "obj/third_party/blink/renderer/modules/webcodecs/webcodecs/video_frame.o") + suffix
    unit = compile_flags(source, "obj/third_party/blink/renderer/platform/cm_account_fingerprint_unittests/account_fingerprint_test.o")
    unit += [flag for flag in module if flag.startswith("-I") and flag not in unit]
    unit += ["-DINSIDE_BLINK", "-DBLINK_PLATFORM_IMPLEMENTATION=1", *suffix]
    targets = {patch.WEB: "obj/third_party/blink/renderer/modules/webcodecs/webcodecs/video_frame.o"}
    for name, obj in [(patch.IMAGE, "image_bitmap"), (patch.OFFSCREEN, "offscreen_canvas"), (patch.HTML, "html_canvas_element")]:
        targets[name] = "obj/third_party/blink/renderer/core/core/" + obj + ".o"
    targets["third_party/blink/renderer/platform/graphics/accelerated_static_bitmap_image.cc"] = "obj/third_party/blink/renderer/platform/platform/accelerated_static_bitmap_image.o"
    targets["third_party/blink/renderer/platform/graphics/static_bitmap_image_transform.cc"] = "obj/third_party/blink/renderer/platform/platform/static_bitmap_image_transform.o"
    targets["media/base/video_frame_metadata.cc"] = "obj/media/base/base/video_frame_metadata.o"
    for name in ("v8_script_value_serializer", "v8_script_value_deserializer"):
        targets["third_party/blink/renderer/bindings/core/v8/serialization/"+name+".cc"] = "obj/third_party/blink/renderer/core/core/"+name+".o"
    pending = {"third_party/blink/renderer/core/messaging/account_canvas_bitmap_ipc.cc",
        "third_party/blink/renderer/core/messaging/account_canvas_bitmap_ipc_test.cc",
        "third_party/blink/renderer/core/messaging/blink_transferable_message_mojom_traits.cc",
        "media/mojo/mojom/video_frame_metadata_mojom_traits.cc",
        "media/mojo/mojom/account_canvas_frame_metadata_mojom_traits_unittest.cc"}
    report = {"scope": "isolated Canvas transfer native helpers; not Core execution", "syntax": [], "compiles": [], "requires_regenerated_mojo": sorted(pending)}
    for index, name in enumerate([*patch.ADDITIONS, *patch.PATHS]):
        if not name.endswith(".cc") or name in pending: continue
        flags = unit if name.endswith(("_test.cc", "_unittest.cc")) else compile_flags(source, targets[name]) + suffix if name in targets else platform
        result = execute(flags + ["-fsyntax-only", str(files[name])], out, "syntax-" + str(index), output)
        report["syntax"].append({"source": name, **result})
        print(json.dumps({"source": name, "exit_code": result["exit_code"], "stderr": result["stderr"][:3000]}), flush=True)
    if all(item["exit_code"] == 0 for item in report["syntax"]):
        objects = []
        native_sources = [HERE / name for name in ("account_canvas_transfer.cc", "account_canvas_transfer_test.cc")]
        for name in ("static_bitmap_image.cc", "unaccelerated_static_bitmap_image.cc", "static_bitmap_image_transform.cc"):
            native_sources.append(source / "third_party/blink/renderer/platform/graphics" / name)
        native_sources.extend([files["media/base/video_frame_metadata.cc"], HERE.parent / "account_rendering_test_main.cc"])
        for path in native_sources:
            obj = output / (path.stem + ".o")
            result = execute(unit + ["-c", str(path), "-o", str(obj)], out, path.stem, output)
            report["compiles"].append({"source": str(path), **result}); objects.append(str(obj))
        if all(item["exit_code"] == 0 for item in report["compiles"]):
            ninja = (out / "obj/third_party/blink/renderer/platform/cm_account_fingerprint_unittests.ninja").read_text()
            line = next(line for line in ninja.splitlines() if line.startswith("build ./cm_account_fingerprint_unittests: link "))
            inputs = shlex.split(line.split(": link ", 1)[1].split(" | ", 1)[0])
            inputs = [item for item in inputs if not Path(item).name.startswith("account_")
                and Path(item).name not in {"run_all_unittests.o", "librun_all_unittests.a"}]
            def value(name):
                return shlex.split(next(line.split(" = ", 1)[1] for line in ninja.splitlines() if line.startswith("  " + name + " = ")))
            app = output / "CanvasExportTests.app/Contents"
            (app / "MacOS").mkdir(parents=True); (app / "Resources").mkdir()
            (app / "Resources/icudtl.dat").symlink_to(out / "icudtl.dat")
            (app / "Info.plist").write_bytes(plistlib.dumps({"CFBundleExecutable": "CanvasExportTests",
                "CFBundleIdentifier": "invalid.cm.offline.canvas.helpers", "CFBundlePackageType": "APPL", "CFBundleVersion": "1"}))
            binary = app / "MacOS/CanvasExportTests"
            link = [unit[0], "-fuse-ld=lld", "--target=arm64-apple-macos", "-nostdlib++", "-isysroot", "sdk/xcode_links/MacOSX27.0.sdk",
                "-mmacos-version-min=13.0", "-Wl,--strict-auto-link", "-Wl,-rpath," + str(out), "-o", str(binary), *inputs, *objects,
                *value("libs"), *value("solibs"), "./libblink_platform.dylib", "./libblink_platform_wtf.dylib", "./libblink_core.dylib",
                "-framework", "CoreFoundation", "-framework", "AppKit"]
            report["link"] = execute(link, out, "link", output)
            if report["link"]["exit_code"] == 0:
                report["tests"] = execute([str(binary), "--gtest_filter=AccountCanvasTransferTest.*", "--single-process-tests"],
                    output, "tests", output, dict(os.environ, DYLD_LIBRARY_PATH=str(out)))
    (output / "result.json").write_text(json.dumps(report, indent=2))
    print(json.dumps({"output": str(output), "syntax_failed": sum(item["exit_code"] != 0 for item in report["syntax"]),
        "link_exit": report.get("link", {}).get("exit_code"), "test_exit": report.get("tests", {}).get("exit_code")}), flush=True)

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, default=ROOT / "target/browser-engine/macos-arm64/src")
    parser.add_argument("--output", type=Path, required=True)
    options = parser.parse_args()
    verify(options.source.resolve(), options.output.resolve())
