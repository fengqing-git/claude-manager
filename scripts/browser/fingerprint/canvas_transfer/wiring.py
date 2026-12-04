"""Register only native Canvas export helpers and the bounded acceptance tests."""
from ..media.renderer.edits import once, within

PLATFORM = "third_party/blink/renderer/platform/BUILD.gn"
WEB = "third_party/blink/renderer/modules/webcodecs/BUILD.gn"
CORE = "third_party/blink/renderer/core/messaging/build.gni"
CONTENT = "content/browser/BUILD.gn"
MOJO = "third_party/blink/public/mojom/BUILD.gn"
HDR = "ui/gfx/mojom/BUILD.gn"
HDR_TRAITS = "ui/gfx/mojom/hdr_metadata_mojom_traits.h"
RENDERING_MAIN = "third_party/blink/renderer/platform/account_rendering_test_main.cc"
MEDIA_MAIN = "content/browser/media/account_media_test_main.cc"
BITMAP_TEST = "third_party/blink/renderer/core/messaging/account_canvas_bitmap_ipc_test.cc"
METADATA_TEST = "media/mojo/mojom/account_canvas_frame_metadata_mojom_traits_unittest.cc"
PATHS = (PLATFORM, WEB, CORE, CONTENT, MOJO, HDR, HDR_TRAITS,
         RENDERING_MAIN, BITMAP_TEST, METADATA_TEST)
ADDITIONS = {MEDIA_MAIN: '''// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "base/functional/bind.h"
#include "base/test/launcher/unit_test_launcher.h"
#include "base/test/test_suite.h"
#include "mojo/core/embedder/embedder.h"

namespace {
class AccountMediaTestSuite final : public base::TestSuite {
 public:
  AccountMediaTestSuite(int argc, char** argv) : TestSuite(argc, argv) {}
 protected:
  void Initialize() override {
    TestSuite::Initialize();
    mojo::core::Init();
  }
};
}

int main(int argc, char** argv) {
  AccountMediaTestSuite suite(argc, argv);
  return base::LaunchUnitTests(
      argc, argv,
      base::BindOnce(&base::TestSuite::Run, base::Unretained(&suite)));
}
'''}


def add(source, anchor, names, indent="    "):
    return once(source, anchor, anchor + "\n" + "\n".join(indent + '"' + name + '",' for name in names))


def apply(path, source):
    if path == PLATFORM:
        source = add(source, '    "account_fingerprint.h",',
            ["graphics/account_canvas_transfer.h", "graphics/account_canvas_transfer.cc"])
        prefix, marker, tests = source.partition('test("cm_account_rendering_unittests") {')
        if not marker: raise ValueError("Native rendering test target is missing")
        tests = add(tests, '    "account_rendering_test_main.cc",',
            ["graphics/account_canvas_transfer_test.cc", "../core/messaging/account_canvas_bitmap_ipc_test.cc"])
        tests = add(tests, '    "//third_party/blink/renderer/modules",',
            ["//third_party/blink/renderer/core", "//mojo/public/cpp/test_support:test_utils",
             "//mojo/core/embedder", "//skia/public/mojom", "//ui/gfx/geometry/mojom",
             "//ui/gfx/mojom", "//ui/gfx/mojom:hdr_metadata",
             "//services/viz/public/mojom/compositing:shared_image_format"])
        return prefix + marker + tests
    if path == WEB:
        return add(source, '    "array_buffer_util.cc",',
            ["account_canvas_video_readback.h", "account_canvas_video_readback.cc"])
    if path == CORE:
        return add(source, "blink_core_sources_messaging = [",
            ["account_canvas_bitmap_ipc.h", "account_canvas_bitmap_ipc.cc"], indent="  ")
    if path == CONTENT:
        prefix, marker, tests = source.partition('test("cm_account_media_unittests") {')
        if not marker: raise ValueError("Native media test target is missing")
        tests = add(tests, '    "media/account_media_devices_test.cc",',
            ["//media/base/account_canvas_frame_metadata_unittest.cc",
             "//media/mojo/mojom/account_canvas_frame_metadata_mojom_traits_unittest.cc",
             "media/account_media_test_main.cc"])
        tests = once(tests, '    "//base/test:run_all_unittests",\n', "")
        tests = add(tests, '    "//content",', ["//media", "//media/mojo/mojom"])
        tests = add(tests, '    "//media/mojo/mojom",', ["//mojo/core/embedder"])
        return prefix + marker + tests
    if path == MOJO:
        def checked_core(body):
            for name in ("//skia/public/mojom", "//ui/gfx/geometry/mojom", "//ui/gfx/mojom"):
                if body.count('"' + name + '"') != 1:
                    raise ValueError("The exact native bitmap Mojo import dependency changed")
            # //ui/gfx/mojom no longer re-exports the HDR metadata import.
            return once(body, '    "//ui/gfx/mojom",\n',
                        '    "//ui/gfx/mojom",\n    "//ui/gfx/mojom:hdr_metadata",\n')
        return within(source, 'mojom("mojom_core") {', '  if (is_android) {', checked_core)
    if path == HDR:
        def shared_hdr(body):
            body = once(body, '      traits_sources = [ "hdr_metadata_mojom_traits.cc" ]',
                '      traits_public_deps = [ ":hdr_metadata_shared_mojom_traits" ]')
            return once(body, "  ]\n}", "  ]\n  blink_cpp_typemaps = cpp_typemaps\n}")
        source = within(source, 'mojom("hdr_metadata") {',
            'component("shared_mojom_traits") {', shared_hdr)
        return once(source, 'component("shared_mojom_traits") {', '''component("hdr_metadata_shared_mojom_traits") {
  output_name = "gfx_hdr_metadata_shared_mojom_traits"
  defines = [ "IS_GFX_HDR_METADATA_SHARED_MOJOM_TRAITS_IMPL" ]
  sources = [
    "hdr_metadata_mojom_traits.cc",
    "hdr_metadata_mojom_traits.h",
  ]
  public_deps = [
    ":hdr_metadata_shared",
    "//base",
    "//skia/public/mojom",
    "//ui/gfx:color_space",
  ]
}

component("shared_mojom_traits") {''')
    if path == HDR_TRAITS:
        source = once(source, '#include "skia/public/mojom/hdr_metadata_mojom_traits.h"',
            '#include "base/component_export.h"\n#include "skia/public/mojom/hdr_metadata_mojom_traits.h"')
        source = once(source, '#include "ui/gfx/mojom/hdr_metadata.mojom.h"',
            '#include "ui/gfx/mojom/hdr_metadata.mojom-shared.h"')
        return once(source, "struct StructTraits<gfx::mojom::HDRMetadataDataView,",
            "struct COMPONENT_EXPORT(GFX_HDR_METADATA_SHARED_MOJOM_TRAITS)\n    StructTraits<gfx::mojom::HDRMetadataDataView,")
    if path == RENDERING_MAIN:
        source = once(source, '#include "base/test/test_suite.h"',
            '#include "base/test/test_suite.h"\n#include "mojo/core/embedder/embedder.h"')
        return once(source, "    features_.InitWithFeatures({}, {});",
            "    features_.InitWithFeatures({}, {});\n    mojo::core::Init();")
    if path == BITMAP_TEST:
        return once(source, '#include "mojo/public/cpp/test_support/test_utils.h"',
            '#include "mojo/public/cpp/test_support/test_utils.h"\n#include "third_party/blink/public/common/messaging/accelerated_static_bitmap_image_mojom_traits.h"')
    if path == METADATA_TEST:
        anchor = "  for (const size_t size : std::array<size_t, 4>{0, 1, 7, wire.size() - 1}) {"
        return once(source, anchor, '''  VideoFrameMetadata unchanged = input;
  unchanged.capture.counter = 47;
  EXPECT_TRUE(mojom::VideoFrameMetadata::Deserialize(nullptr, 0, &unchanged));
  EXPECT_EQ(unchanged.account_canvas_origin, input.account_canvas_origin);
  EXPECT_EQ(unchanged.capture.counter, 47);
  for (const size_t size : std::array<size_t, 3>{1, 7, wire.size() - 1}) {
    SCOPED_TRACE(size);''')
    raise ValueError("Unknown native Canvas build target")
