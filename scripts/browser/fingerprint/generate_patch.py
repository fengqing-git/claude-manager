#!/usr/bin/env python3
"""Generate a reviewed native fingerprint patch without editing a checkout."""

import argparse
import difflib
import hashlib
import json
from pathlib import Path
import subprocess

if __package__:
    from .audio import patch as audio_patch
else:
    from audio import patch as audio_patch

HERE = Path(__file__).resolve().parent
LOCK = HERE.parent / "source-lock.json"
PLATFORM = "third_party/blink/renderer/platform/"
ADDITIONS = {
    "account_fingerprint.h": PLATFORM + "account_fingerprint.h",
    "account_fingerprint.cc": PLATFORM + "account_fingerprint.cc",
    "account_fingerprint_test.cc": PLATFORM + "account_fingerprint_test.cc",
    "account_rendering_test_main.cc": PLATFORM + "account_rendering_test_main.cc",
    "web_account_fingerprint.h": "third_party/blink/public/platform/web_account_fingerprint.h",
    "account_fingerprint_image.h": PLATFORM + "graphics/account_fingerprint_image.h",
    "account_fingerprint_image.cc": PLATFORM + "graphics/account_fingerprint_image.cc",
    "account_profile_seed.h": "third_party/blink/public/common/fingerprinting/account_profile_seed.h",
    "account_profile_seed.cc": "third_party/blink/common/fingerprinting/account_profile_seed.cc",
    "canvas/account_canvas_readback.cc": PLATFORM + "graphics/account_canvas_readback.cc",
    "canvas/account_canvas_readback_test.cc": PLATFORM + "graphics/account_canvas_readback_test.cc",
    "audio/account_audio_readback.h": PLATFORM + "audio/account_audio_readback.h",
    "audio/account_audio_readback_test.cc": PLATFORM + "audio/account_audio_readback_test.cc",
}


def replace_once(content, before, after):
    if content.count(before) != 1:
        raise ValueError("A fingerprint patch anchor is missing or ambiguous")
    return content.replace(before, after, 1)


def include(content, header):
    return replace_once(content, "namespace blink {", '#include "' + header + '"\n\nnamespace blink {')


def transform(path, content):
    if path == PLATFORM + "BUILD.gn":
        content = replace_once(content, '    "accept_languages_watcher.h",',
            '    "accept_languages_watcher.h",\n    "account_fingerprint.cc",\n    "account_fingerprint.h",\n'
            '    "audio/account_audio_readback.h",\n    "graphics/account_canvas_readback.cc",')
        content = replace_once(content, '    "graphics/bitmap_image.cc",',
            '    "graphics/account_fingerprint_image.cc",\n    "graphics/account_fingerprint_image.h",\n    "graphics/bitmap_image.cc",')
        content = replace_once(content, '    "animation/animation_translation_util_test.cc",',
            '    "account_fingerprint_test.cc",\n    "animation/animation_translation_util_test.cc",')
        return content + '''
test("cm_account_fingerprint_unittests") {
  sources = [
    "account_fingerprint.cc",
    "account_fingerprint_test.cc",
    "audio/account_audio_readback_test.cc",
    "graphics/account_canvas_readback.cc",
    "graphics/account_canvas_readback_test.cc",
  ]
  defines = [ "BLINK_PLATFORM_IMPLEMENTATION=1" ]
  deps = [
    "//base",
    "//base/test:run_all_unittests",
    "//crypto",
    "//testing/gtest",
    "//third_party/blink/public/common",
  ]
}
'''
    if path == "third_party/blink/public/BUILD.gn":
        return replace_once(content, '    "platform/web_cache.h",',
            '    "platform/web_account_fingerprint.h",\n    "platform/web_cache.h",')
    if path == "third_party/blink/public/common/BUILD.gn":
        return replace_once(content, '    "device_memory/approximated_device_memory.h",',
            '    "device_memory/approximated_device_memory.h",\n'
            '    "fingerprinting/account_profile_seed.h",')
    if path == "third_party/blink/common/BUILD.gn":
        content = replace_once(content, '    "device_memory/approximated_device_memory.cc",',
            '    "device_memory/approximated_device_memory.cc",\n'
            '    "fingerprinting/account_profile_seed.cc",')
        return replace_once(content, '    "//build:chromecast_buildflags",',
            '    "//build:chromecast_buildflags",\n    "//crypto",')
    if path.endswith("canvas2d/base_rendering_context_2d.cc"):
        content = include(content, PLATFORM + "graphics/account_fingerprint_image.h")
        return replace_once(content, "    if (!read_pixels_successful) {", """    if (read_pixels_successful) {
      CHECK(ApplyAccountFingerprintToPixmap(image_data_pixmap, sx, sy));
    }
    if (!read_pixels_successful) {""")
    if path.endswith("graphics/image_data_buffer.h"):
        return replace_once(content, "  bool IsValid() { return is_valid_; }", "  bool ApplyAccountFingerprint();\n  bool IsValid() { return is_valid_; }")
    if path.endswith("graphics/image_data_buffer.cc"):
        content = include(content, PLATFORM + "graphics/account_fingerprint_image.h")
        before = "  if (!buffer->IsValid())\n    return nullptr;\n  return buffer;"
        if content.count(before) != 2:
            raise ValueError("Both image export constructors must be covered")
        content = content.replace(before, "  if (!buffer->IsValid() || !buffer->ApplyAccountFingerprint())\n    return nullptr;\n  return buffer;")
        return replace_once(content, "base::span<const uint8_t> ImageDataBuffer::PixelData() const {", """bool ImageDataBuffer::ApplyAccountFingerprint() {
  sk_sp<SkImage> copy;
  if (!CopyPixelsForAccountFingerprint(pixmap_, &copy)) {
    return false;
  }
  if (copy) {
    retained_image_ = std::move(copy);
    return retained_image_->peekPixels(&pixmap_);
  }
  return true;
}

base::span<const uint8_t> ImageDataBuffer::PixelData() const {""")
    if path.endswith("canvas/canvas_async_blob_creator.cc"):
        content = include(content, PLATFORM + "graphics/account_fingerprint_image.h")
        return replace_once(content, "  idle_task_status_ = kIdleTaskNotSupported;", """  if (static_bitmap_image_loaded_) {
    sk_sp<SkImage> copy;
    if (!CopyPixelsForAccountFingerprint(src_data_, &copy)) {
      static_bitmap_image_loaded_ = false;
    } else if (copy) {
      skia_image_ = std::move(copy);
      static_bitmap_image_loaded_ = skia_image_->peekPixels(&src_data_);
    }
  }

  idle_task_status_ = kIdleTaskNotSupported;""")
    if path.endswith("webaudio/offline_audio_context.h"):
        return replace_once(content, "  uint32_t committed_frames_ = 0;\n",
            "  uint32_t committed_frames_ = 0;\n\n"
            "  // Frames already handed to script, across every rendered chunk.\n"
            "  uint64_t account_rendered_frames_ = 0;\n")
    if path.endswith("webaudio/offline_audio_context.cc"):
        content = include(content, PLATFORM + "account_fingerprint.h")
        # A chunk reaches script through its own promise before any complete event.
        return replace_once(content, """  // Keep the target queued across `Resolve()` so synchronous thenable getters
  // can enqueue more chunks without starting a duplicate render.
  resolver->Resolve(rendered_buffer.Get());""", """  if (const auto* fingerprint = CurrentAccountFingerprint()) {
    for (unsigned channel = 0; channel < rendered_buffer->numberOfChannels();
         ++channel) {
      CHECK(fingerprint->PerturbAudio(
          rendered_buffer->getChannelData(channel)->AsSpan(), channel,
          account_rendered_frames_));
    }
  }
  account_rendered_frames_ += rendered_buffer->length();

  // Keep the target queued across `Resolve()` so synchronous thenable getters
  // can enqueue more chunks without starting a duplicate render.
  resolver->Resolve(rendered_buffer.Get());""")
    if path == audio_patch.PATH:
        return audio_patch.transform(content)
    raise ValueError("Unknown native fingerprint patch target")


TARGETS = [
    PLATFORM + "BUILD.gn",
    "third_party/blink/public/BUILD.gn",
    "third_party/blink/public/common/BUILD.gn",
    "third_party/blink/common/BUILD.gn",
    "third_party/blink/renderer/modules/canvas/canvas2d/base_rendering_context_2d.cc",
    PLATFORM + "graphics/image_data_buffer.h",
    PLATFORM + "graphics/image_data_buffer.cc",
    "third_party/blink/renderer/core/html/canvas/canvas_async_blob_creator.cc",
    "third_party/blink/renderer/modules/webaudio/offline_audio_context.h",
    "third_party/blink/renderer/modules/webaudio/offline_audio_context.cc",
    audio_patch.PATH,
]


def digest(content):
    return hashlib.sha256(content.encode("utf-8")).hexdigest()


def generate(source, platform):
    lock = json.loads(LOCK.read_text(encoding="utf-8"))
    revision = lock["platforms"][platform]["revision"]
    source = source.absolute()
    if source.is_symlink() or source.resolve() != source:
        raise ValueError("The source directory cannot be a symlink")
    head = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=source, text=True).strip()
    if head != revision:
        raise ValueError("The source revision differs from the locked platform")
    edits = {}
    for path in TARGETS:
        original = subprocess.check_output(["git", "show", "HEAD:" + path], cwd=source).decode("utf-8")
        file = source / path
        if file.is_symlink() or file.read_text(encoding="utf-8") != original:
            raise ValueError("A patch target has unreviewed changes: " + path)
        edits[path] = (original, transform(path, original))
    for name, destination in ADDITIONS.items():
        if (source / destination).exists() or (source / destination).is_symlink():
            raise ValueError("A native fingerprint addition already exists")
        edits[destination] = ("", (HERE / name).read_text(encoding="utf-8"))
    chunks = []
    records = []
    for path, (before, after) in sorted(edits.items()):
        chunks.append("diff --git a/" + path + " b/" + path + "\n")
        if not before:
            chunks.append("new file mode 100644\n")
        chunks.extend(difflib.unified_diff(before.splitlines(True), after.splitlines(True),
            fromfile="a/" + path if before else "/dev/null", tofile="b/" + path))
        records.append({"path": path, "before_sha256": digest(before), "after_sha256": digest(after)})
    patch = "".join(chunks)
    return patch, {"platform": platform, "revision": revision,
        "algorithm_version": 1, "patch_sha256": digest(patch), "files": records,
        "build_status": "not_run", "runtime_gate": "not_run",
        "limitations": ["Renderer seed delivery must be connected before activation",
            "Canvas covers visible unpremultiplied RGBA8/BGRA8/F16/F32; transparent and special float samples retain native values",
            "Analyser readbacks share canonical protected samples; byte quantization need not retain every sub-byte identity difference",
            "Original playback buses, arbitrary AudioBuffers and mathematical GPU results are not modified"]}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, required=True)
    parser.add_argument("--platform", choices=("macos-arm64", "windows-x64"), required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    patch, receipt = generate(args.source, args.platform)
    output = args.output.absolute()
    if output.is_symlink() or output.exists() or not output.parent.is_dir():
        raise ValueError("Select a new patch file in an existing directory")
    with output.open("x", encoding="utf-8", newline="\n") as stream:
        stream.write(patch)
    with output.with_suffix(output.suffix + ".json").open("x", encoding="utf-8", newline="\n") as stream:
        json.dump(receipt, stream, indent=2)
        stream.write("\n")
    print(json.dumps({"patch": str(output), "sha256": receipt["patch_sha256"],
                      "build_status": "not_run", "runtime_gate": "not_run"}))


if __name__ == "__main__":
    main()
