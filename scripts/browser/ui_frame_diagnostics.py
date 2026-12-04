"""Add opt-in numeric first-frame diagnostics without changing window behavior."""

PATHS = (
    "ui/views/cocoa/native_widget_mac_ns_window_host.mm",
    "components/remote_cocoa/app_shim/native_widget_ns_window_bridge.mm",
)
ADDITIONS = {}
FLAG = "CM_NATIVE_UI_FIRST_FRAME_DIAGNOSTICS"
LIMIT = 96

INCLUDES = """#include <algorithm>
#include <atomic>
#include <cstdio>
#include <cstdlib>
#include <cstring>"""

HELPER = r"""void CmUiFirstFrameDiagnostic(const char* event,
                              int visible,
                              int suspended,
                              int width,
                              int height,
                              int pixel_width,
                              int pixel_height,
                              double scale,
                              int match,
                              int pending_alpha,
                              double pending_alpha_value,
                              double window_alpha) {
  static const bool enabled = [] {
    const char* value = std::getenv("CM_NATIVE_UI_FIRST_FRAME_DIAGNOSTICS");
    // SAFETY: getenv returns a NUL-terminated string; comparison is read-only.
    return value && UNSAFE_BUFFERS(std::strcmp(value, "1")) == 0;
  }();
  if (!enabled) {
    return;
  }
  static std::atomic<unsigned int> records{0};
  unsigned int count = records.load(std::memory_order_relaxed);
  do {
    if (count >= 96) {
      return;
    }
  } while (!records.compare_exchange_weak(count, count + 1,
                                         std::memory_order_relaxed,
                                         std::memory_order_relaxed));
  // SAFETY: The format and every event argument are fixed string literals.
  UNSAFE_BUFFERS(std::fprintf(stderr,
               "CM_UI_FRAME event=%s visible=%d suspended=%d width=%d height=%d "
               "pixel_width=%d pixel_height=%d scale=%.6f match=%d "
               "pending_alpha=%d pending_alpha_value=%.6f window_alpha=%.6f\n",
               event, visible, suspended, width, height, pixel_width,
               pixel_height, scale, match, pending_alpha, pending_alpha_value,
               window_alpha));
}

"""


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing or ambiguous UI first-frame diagnostic anchor")
    return source.replace(before, after, 1)


def host_edits():
    return (
        ("namespace {\n\nBASE_FEATURE(kAlwaysMoveWindowsToOriginalSpaces,",
         "namespace {\n\n" + HELPER + "BASE_FEATURE(kAlwaysMoveWindowsToOriginalSpaces,"),
        ("  const bool was_layer_visible = layer()->visible();\n",
         """  const bool was_layer_visible = layer()->visible();
  CmUiFirstFrameDiagnostic(
      "host_compositor_visibility", layer_visible, -1,
      content_bounds_in_screen_.width(), content_bounds_in_screen_.height(),
      -1, -1, display_.device_scale_factor(), -1, -1, -1, -1);
"""),
        ("    compositor_->Unsuspend();\n    if (compositor_->compositor()->IsVisible() &&",
         """    compositor_->Unsuspend();
    CmUiFirstFrameDiagnostic(
        "host_unsuspend", layer_visible, 0, content_bounds_in_screen_.width(),
        content_bounds_in_screen_.height(), -1, -1,
        display_.device_scale_factor(), -1, -1, -1, -1);
    if (compositor_->compositor()->IsVisible() &&"""),
        ("      compositor_->Suspend();\n",
         """      compositor_->Suspend();
      CmUiFirstFrameDiagnostic(
          "host_suspend", layer_visible, 1, content_bounds_in_screen_.width(),
          content_bounds_in_screen_.height(), -1, -1,
          display_.device_scale_factor(), -1, -1, -1, -1);
"""),
        ("  TRACE_EVENT(\"ui\", __PRETTY_FUNCTION__, \"window_visible\", window_visible);\n",
         """  TRACE_EVENT("ui", __PRETTY_FUNCTION__, "window_visible", window_visible);
  CmUiFirstFrameDiagnostic(
      "host_visibility", window_visible, -1, content_bounds_in_screen_.width(),
      content_bounds_in_screen_.height(), -1, -1,
      display_.device_scale_factor(), -1, -1, -1, -1);
"""),
        ("  content_bounds_in_screen_ = new_content_bounds_in_screen;\n",
         """  content_bounds_in_screen_ = new_content_bounds_in_screen;
  CmUiFirstFrameDiagnostic(
      "host_geometry", is_visible_, -1, content_bounds_in_screen_.width(),
      content_bounds_in_screen_.height(), -1, -1,
      display_.device_scale_factor(), -1, -1, -1, -1);
"""),
        ("    gfx::CALayerParams ca_layer_params) {\n",
         """    gfx::CALayerParams ca_layer_params) {
  CmUiFirstFrameDiagnostic(
      "host_frame", is_visible_, -1, content_bounds_in_screen_.width(),
      content_bounds_in_screen_.height(), ca_layer_params.pixel_size.width(),
      ca_layer_params.pixel_size.height(), ca_layer_params.scale_factor,
      -1, -1, -1, -1);
"""),
    )


def bridge_edits():
    return (
        ("namespace {\nconstexpr auto kUIPaintTimeout",
         "namespace {\n" + HELPER + "constexpr auto kUIPaintTimeout"),
        ("        window_.alphaValue = 0.0;\n",
         """        window_.alphaValue = 0.0;
        CmUiFirstFrameDiagnostic(
            "bridge_alpha_wait", window_.visible, -1,
            content_dip_size_.width(), content_dip_size_.height(), -1, -1,
            window_.backingScaleFactor, -1, pending_alpha_value_.has_value(),
            pending_alpha_value_.value_or(-1), window_.alphaValue);
"""),
        ("  const bool window_visible = [window_ isVisible];\n",
         """  const bool window_visible = [window_ isVisible];
  CmUiFirstFrameDiagnostic(
      "bridge_visibility", window_visible, -1, content_dip_size_.width(),
      content_dip_size_.height(), -1, -1, window_.backingScaleFactor, -1,
      pending_alpha_value_.has_value(), pending_alpha_value_.value_or(-1),
      window_.alphaValue);
"""),
        ("      ca_layer_params.pixel_size, ca_layer_params.scale_factor));\n",
         """      ca_layer_params.pixel_size, ca_layer_params.scale_factor));
  CmUiFirstFrameDiagnostic(
      "bridge_frame", window_.visible, -1, content_dip_size_.width(),
      content_dip_size_.height(), ca_layer_params.pixel_size.width(),
      ca_layer_params.pixel_size.height(), ca_layer_params.scale_factor,
      content_dip_size_ == frame_dip_size, pending_alpha_value_.has_value(),
      pending_alpha_value_.value_or(-1), window_.alphaValue);
"""),
        ("    pending_alpha_value_ = std::nullopt;\n",
         """    pending_alpha_value_ = std::nullopt;
    CmUiFirstFrameDiagnostic(
        "bridge_alpha_restored", window_.visible, -1, content_dip_size_.width(),
        content_dip_size_.height(), -1, -1, window_.backingScaleFactor, 1,
        pending_alpha_value_.has_value(), pending_alpha_value_.value_or(-1),
        window_.alphaValue);
"""),
    )


def edits(path):
    if path not in PATHS:
        raise ValueError("Unknown UI first-frame diagnostic target")
    return (("#include <algorithm>", INCLUDES),
            ('#include "base/no_destructor.h"',
             '#include "base/compiler_specific.h"\n#include "base/no_destructor.h"')) + (
        host_edits() if path == PATHS[0] else bridge_edits())


def apply(path, source):
    replacements = edits(path)
    if "CmUiFirstFrameDiagnostic" in source or FLAG in source:
        raise ValueError("UI first-frame diagnostics are already present")
    for before, after in replacements:
        source = once(source, before, after)
    return source
