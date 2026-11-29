"""Register the account privacy sources and bounded native test targets."""

PATHS = (
    "third_party/blink/renderer/platform/BUILD.gn",
    "third_party/blink/renderer/modules/speech/BUILD.gn",
    "third_party/blink/renderer/modules/mediastream/BUILD.gn",
    "third_party/blink/renderer/core/frame/build.gni",
)


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing or ambiguous account build anchor")
    return source.replace(before, after, 1)


def apply(path, source):
    if path == PATHS[0]:
        source = once(source, '    "account_fingerprint.h",', '''    "account_fingerprint.h",
    "account_device_profile.h",
    "graphics/account_gpu_profile.h",
    "graphics/account_gpu_labels.h",
    "graphics/account_webgpu_policy.h",
    "graphics/account_gpu_color_format.h",
    "graphics/account_gpu_readback.h",
    "fonts/account_font_policy.cc",
    "fonts/account_font_policy.h",
    "fonts/account_font_names.cc",
    "fonts/account_font_names.h",''')
        source = once(source, '      "fonts/mac/font_cache_mac.mm",', '''      "fonts/mac/account_font_source_mac.h",
      "fonts/mac/account_font_source_mac.mm",
      "fonts/mac/font_cache_mac.mm",''')
        prefix, marker, tests = source.partition('test("cm_account_fingerprint_unittests") {')
        if not marker:
            raise ValueError("Missing native account fingerprint tests")
        tests = '\n  if (is_mac) {\n    frameworks = [ "CoreText.framework" ]\n  }' + tests
        tests = once(tests, '    "account_fingerprint_test.cc",', '''    "account_fingerprint_test.cc",
    "account_device_profile_test.cc",
    "account_gpu_capabilities_test.cc",
    "account_gpu_format_test.cc",
    "fonts/account_font_policy.cc",
    "fonts/account_font_policy_test.cc",''')
        tests = once(tests, '    "//testing/gtest",',
                     '    "//testing/gtest",\n    "//ui/gfx/geometry",\n'
                     '    "//ui/gfx:test_support",')
        source = prefix + marker + tests
        return source + '''
test("cm_account_rendering_unittests") {
  sources = [
    "account_rendering_test_main.cc",
    "fonts/account_font_names_test.cc",
    "../modules/speech/account_speech_policy_test.cc",
    "../modules/mediastream/account_media_policy_test.cc",
  ]
  configs += [
    "//third_party/blink/renderer/platform/wtf:wtf_config",
    "//third_party/blink/renderer:config",
    "//third_party/blink/renderer:inside_blink",
  ]
  deps = [
    ":platform",
    "//base",
    "//base/test:test_support",
    "//testing/gtest",
    "//third_party/blink/renderer/modules",
    "//third_party/harfbuzz",
  ]
}
'''
    if path == PATHS[1]:
        return once(source, 'blink_modules_sources("speech") {\n  sources = [', '''blink_modules_sources("speech") {
  sources = [
    "account_speech_policy.cc",
    "account_speech_policy.h",''')
    if path == PATHS[2]:
        return once(source, 'blink_modules_sources("mediastream") {\n  sources = [', '''blink_modules_sources("mediastream") {
  sources = [
    "account_media_policy.cc",
    "account_media_policy.h",''')
    if path == PATHS[3]:
        if (source.count('blink_core_sources_frame = [') != 1 or
                'account_screen_' in source):
            raise ValueError("Expected the verified native frame build baseline")
        return source
    raise ValueError("Unknown account build target")
