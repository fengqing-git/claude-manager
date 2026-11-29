"""Extend the preserved fingerprint baseline through the product layer."""

from ..audio import patch as audio_patch

PLATFORM = "third_party/blink/renderer/platform/"
CANVAS = "third_party/blink/renderer/modules/canvas/canvas2d/base_rendering_context_2d.cc"
PATHS = (PLATFORM + "BUILD.gn", CANVAS, audio_patch.PATH)


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing or ambiguous canvas readback anchor")
    return source.replace(before, after, 1)


def apply(path, source):
    if path == PATHS[0]:
        names = ("audio/account_audio_readback.h", "graphics/account_canvas_readback.cc",
                 "audio/account_audio_readback_test.cc", "graphics/account_canvas_readback_test.cc")
        expected = {names[0]: 1, names[1]: 2, names[2]: 1, names[3]: 1}
        found = {name: source.count('"' + name + '"') for name in names}
        if found == expected:
            return source
        if any(found.values()):
            raise ValueError("Partial canvas/audio build registration")
        source = once(source, '    "account_fingerprint.h",',
                      '    "account_fingerprint.h",\n    "audio/account_audio_readback.h",\n'
                      '    "graphics/account_canvas_readback.cc",')
        prefix, marker, tests = source.partition('test("cm_account_fingerprint_unittests") {')
        if not marker:
            raise ValueError("Missing native fingerprint test target")
        tests = once(tests, '    "account_fingerprint_test.cc",',
                     '    "account_fingerprint_test.cc",\n    "audio/account_audio_readback_test.cc",\n'
                     '    "graphics/account_canvas_readback.cc",\n'
                     '    "graphics/account_canvas_readback_test.cc",')
        return prefix + marker + tests
    if path == CANVAS:
        active = "CHECK(ApplyAccountFingerprintToPixmap(image_data_pixmap, sx, sy));"
        if active in source:
            if (source.count(active) != 1 or source.count(
                    '#include "' + PLATFORM + 'graphics/account_fingerprint_image.h"') != 1):
                raise ValueError("Ambiguous active canvas readback hook")
            return source
        source = once(source, '#include "' + PLATFORM + 'account_fingerprint.h"',
                      '#include "' + PLATFORM + 'graphics/account_fingerprint_image.h"')
        old = """    if (read_pixels_successful) {
      const auto* fingerprint = CurrentAccountFingerprint();
      const auto color_type = image_data_pixmap.colorType();
      if (fingerprint && (color_type == kRGBA_8888_SkColorType ||
                          color_type == kBGRA_8888_SkColorType)) {
        CHECK(fingerprint->PerturbOpaqueRgba8(
            gfx::SkPixmapToWritableSpan(image_data_pixmap), sw, sh,
            image_data_pixmap.rowBytes(), color_type == kBGRA_8888_SkColorType,
            sx, sy));
      }
    }"""
        return once(source, old, """    if (read_pixels_successful) {
      CHECK(ApplyAccountFingerprintToPixmap(image_data_pixmap, sx, sy));
    }""")
    if path == audio_patch.PATH:
        if audio_patch.HEADER in source:
            if (source.count(audio_patch.HEADER) != 1 or
                    source.count("AccountAudioReadback account_readback(") != 4):
                raise ValueError("Ambiguous active audio readback hooks")
            return source
        return audio_patch.transform(source)
    raise ValueError("Unknown canvas/audio readback target")
