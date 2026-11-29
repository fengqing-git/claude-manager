#!/usr/bin/env python3
"""Export an auditable combined patch without modifying the active checkout."""

import argparse
import difflib
import json
from datetime import datetime, timezone
from pathlib import Path, PurePosixPath

from apply_patches import MAC, digest, run, validate
from platforms import add_arguments, layout
from prepare_support import atomic_json, preparation_lock

MEDIA_CAPTURE_PATHS = {
    "media/base/audio_parameters.h", "media/base/audio_parameters.cc",
    "media/audio/apple/audio_low_latency_input.cc", "media/webrtc/audio_processor.cc",
    "media/webrtc/account_capture_processing.h",
    "media/webrtc/BUILD.gn",
    "media/base/video_frame_metadata.h", "media/base/video_frame_metadata.cc",
    "media/mojo/mojom/media_types.mojom",
    "media/mojo/mojom/video_frame_metadata_mojom_traits.h",
    "media/mojo/mojom/video_frame_metadata_mojom_traits.cc",
    "media/base/account_canvas_frame_metadata_unittest.cc",
    "media/mojo/mojom/account_canvas_frame_metadata_mojom_traits_unittest.cc",
}


def native_source_path(value):
    if (not isinstance(value, str) or len(value) > 4096 or "\\" in value or ":" in value
            or any(ord(character) < 32 or ord(character) == 127 for character in value)):
        raise ValueError("Unsafe native source inventory")
    path = PurePosixPath(value)
    if (not path.parts or str(path) != value or path.is_absolute() or ".." in path.parts
            or (path.parts[0] not in {"base", "chrome", "components", "content", "device", "net", "sandbox", "services", "third_party", "ui"}
                and str(path) not in MEDIA_CAPTURE_PATHS)):
        raise ValueError("Unsafe native source inventory")
    return str(path)


def export(target=MAC):
    with preparation_lock(target.root):
        export_locked(target)


def export_locked(target=MAC):
    environment, revision, lock_hash = validate(target)
    receipt_path = target.state / "patch-receipt.json"
    receipt = json.loads(receipt_path.read_text(encoding="utf-8"))
    originals = {}
    for group in receipt["patches"]:
        if not group["applied"]:
            continue
        for file in group["files"]:
            path = native_source_path(file["path"])
            originals.setdefault(path, file["before_sha256"])
    chunks, files = [], []
    for path, before_hash in sorted(originals.items()):
        before = "" if before_hash is None else run(
            ["git", "show", "HEAD:" + path], environment, target.source, text=True).stdout
        if before_hash is not None and digest(before.encode()) != before_hash:
            raise ValueError("The recorded original differs from the locked Git object")
        after = (target.source / path).read_text(encoding="utf-8")
        if before == after:
            continue
        chunks.append("diff --git a/" + path + " b/" + path + "\n")
        if before_hash is None:
            chunks.append("new file mode 100644\n")
        chunks.extend(difflib.unified_diff(before.splitlines(True), after.splitlines(True),
            fromfile="/dev/null" if before_hash is None else "a/" + path,
            tofile="b/" + path))
        files.append({"path": path, "before_sha256": before_hash,
                      "after_sha256": digest(after.encode())})
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S.%fZ")
    patch = target.state / ("native-combined-" + stamp + ".patch")
    payload = "".join(chunks).encode()
    with patch.open("xb") as output:
        output.write(payload)
    preparation = target.work / "preparation-receipt.json"
    provenance = json.loads(preparation.read_text(encoding="utf-8"))
    evidence = {"source_revision": revision, "source_lock_sha256": lock_hash,
                "platform": target.platform,
                "patch": str(patch), "patch_sha256": digest(payload),
                "patch_chain_receipt_sha256": digest(receipt_path.read_bytes()),
                "preparation_receipt_sha256": digest(preparation.read_bytes()),
                "source_substitutions": provenance.get("source_substitutions", []),
                "files": files, "reverse_apply_check": "not_run",
                "checkout_modified": False, "runtime_gate": "not_run",
                "compile_evidence": "separate native-build stage receipts"}
    try:
        run(["git", "apply", "--reverse", "--check", "--whitespace=error", str(patch)],
            environment, target.source)
        evidence["reverse_apply_check"] = "passed"
    finally:
        atomic_json(patch.with_suffix(".patch.json"), evidence)
    print(json.dumps({"patch": str(patch), "sha256": evidence["patch_sha256"],
                      "files": len(files), "reverse_apply_check": evidence["reverse_apply_check"],
                      "checkout_modified": False}))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    add_arguments(parser)
    options = parser.parse_args()
    export(layout(options.platform, options.work_dir))
