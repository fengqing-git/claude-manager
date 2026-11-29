"""Native managed camera/microphone capture, without modifying non-device streams."""
from pathlib import Path
from . import aec_patch, audio_patch, capabilities_patch, constraints_patch, labels_patch, photo_patch, video_patch
HERE = Path(__file__).resolve().parent
PLATFORM = "third_party/blink/renderer/platform/mediastream/"
MODULES = "third_party/blink/renderer/modules/"
ADDITIONS = {PLATFORM + name: HERE / name for name in (
    "account_audio_capture.h", "account_audio_capture.cc", "account_audio_capture_test.cc")}
ADDITIONS.update({MODULES + "mediastream/" + name: HERE / name for name in (
    "account_capture_constraints.h", "account_capture_constraints.cc", "account_capture_constraints_test.cc",
    "account_audio_processing.cc", "account_audio_processing_test.cc",
    "account_capture_capabilities.h", "account_capture_capabilities.cc",
    "account_camera_capture.h", "account_camera_capture.cc", "account_camera_capture_test.cc")})
ADDITIONS.update({MODULES + "imagecapture/" + name: HERE / name for name in (
    "account_capture_photo.h", "account_capture_photo.cc")})
ADDITIONS["media/webrtc/account_capture_processing.h"] = HERE / "account_capture_processing.h"
RECIPES = (audio_patch, capabilities_patch, constraints_patch, labels_patch, photo_patch, video_patch, aec_patch)
PATHS = tuple(dict.fromkeys(path for module in RECIPES for path in module.PATHS))


def apply(path, source):
    changed = False
    for module in RECIPES:
        if path in module.PATHS:
            source = module.apply(path, source)
            changed = True
    if not changed: raise ValueError("Unknown managed capture recipe target")
    return source
