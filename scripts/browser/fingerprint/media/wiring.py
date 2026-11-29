"""Register native media components and configure them only through private seeds."""

PATHS = (
    "third_party/blink/public/common/BUILD.gn",
    "third_party/blink/common/BUILD.gn",
    "third_party/blink/renderer/platform/BUILD.gn",
    "third_party/blink/renderer/modules/mediastream/BUILD.gn",
    "third_party/blink/renderer/modules/imagecapture/BUILD.gn",
    "content/browser/BUILD.gn",
    "chrome/common/cm_browser_mode.cc",
    "third_party/blink/renderer/platform/account_fingerprint.cc",
    "media/webrtc/BUILD.gn",
)


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing or ambiguous private media integration anchor")
    return source.replace(before, after, 1)


def add(source, anchor, names):
    return once(source, anchor, anchor + "\n" + "\n".join('    "' + name + '",' for name in names))


def apply(path, source):
    if path == PATHS[0]:
        return add(source, '    "fingerprinting/account_profile_seed.h",',
                   ["fingerprinting/account_media_profile.h"])
    if path == PATHS[1]:
        return add(source, '    "fingerprinting/account_profile_seed.cc",',
                   ["fingerprinting/account_media_profile.cc"])
    if path == PATHS[2]:
        source = add(source, '    "account_fingerprint.h",',
                     ["mediastream/account_audio_capture.h", "mediastream/account_audio_capture.cc"])
        source = add(source, '    "account_rendering_test_main.cc",',
                     ["mediastream/account_audio_capture_test.cc",
                      "../modules/mediastream/account_camera_capture_test.cc",
                      "../modules/mediastream/account_audio_processing_test.cc",
                      "../modules/mediastream/account_capture_constraints_test.cc"])
        prefix, marker, tests = source.partition('test("cm_account_rendering_unittests") {')
        if not marker:
            raise ValueError("The native rendering test target is missing")
        tests = add(tests, '    "//base",',
                    ["//base/test:test_support", "//media", "//skia", "//ui/gfx:test_support"])
        return prefix + marker + tests
    if path == PATHS[3]:
        return add(source, '    "account_media_policy.h",', [
            "account_capture_constraints.h", "account_capture_constraints.cc",
            "account_audio_processing.cc",
            "account_capture_capabilities.h", "account_capture_capabilities.cc",
            "account_camera_capture.h", "account_camera_capture.cc"])
    if path == PATHS[4]:
        return once(source, 'blink_modules_sources("imagecapture") {\n  sources = [',
                    'blink_modules_sources("imagecapture") {\n  sources = [\n'
                    '    "account_capture_photo.h",\n    "account_capture_photo.cc",')
    if path == PATHS[5]:
        if 'import("//testing/test.gni")' not in source:
            anchor = 'import("//base/allocator/partition_allocator/partition_alloc.gni")'
            source = once(source, anchor, anchor + '\nimport("//testing/test.gni")')
        source = add(source, '    "media/media_devices_util.cc",',
                     ["media/account_media_devices.h", "media/account_media_devices.cc"])
        return source + '''
test("cm_account_media_unittests") {
  sources = [
    "//third_party/blink/common/fingerprinting/account_media_profile_test.cc",
    "media/account_media_devices_test.cc",
  ]
  deps = [
    "//base",
    "//base/test:test_support",
    "//base/test:run_all_unittests",
    "//content",
    "//testing/gtest",
    "//third_party/blink/public/common",
    "//ui/gfx:test_support",
    "//url",
  ]
}
'''
    header = 'third_party/blink/public/common/fingerprinting/account_media_profile.h'
    if path == PATHS[6]:
        source = once(source, '#include "third_party/blink/public/common/fingerprinting/account_profile_seed.h"',
                      '#include "third_party/blink/public/common/fingerprinting/account_profile_seed.h"\n'
                      '#include "' + header + '"')
        return once(source, '  GetState().configuration = std::move(configuration);',
                    '  GetState().configuration = std::move(configuration);\n'
                    '  blink::ConfigureAccountMediaProfile(GetState().configuration->seed);')
    if path == PATHS[7]:
        source = once(source, '#include "third_party/blink/public/platform/web_account_fingerprint.h"',
                      '#include "third_party/blink/public/platform/web_account_fingerprint.h"\n'
                      '#include "' + header + '"')
        return once(source, '  state.fingerprint.emplace(seed, algorithm_version);',
                    '  ConfigureAccountMediaProfile(seed);\n'
                    '  state.fingerprint.emplace(seed, algorithm_version);')
    if path == PATHS[8]:
        return add(source, '    "audio_processor.cc",', ["account_capture_processing.h"])
    raise ValueError("Unknown private media integration target")
