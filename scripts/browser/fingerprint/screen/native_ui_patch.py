"""Keep DOM wheel units and native menu anchors tied to real layout units."""

FINGERPRINT = "third_party/blink/renderer/platform/account_fingerprint.h"


def apply_select(source, once):
    source = once(source,
                  '#include "third_party/blink/renderer/platform/text/text_direction.h"',
                  '#include "' + FINGERPRINT + '"\n'
                  '#include "third_party/blink/renderer/platform/text/text_direction.h"')
    return once(source,
                """  const Page* page = frame ? frame->GetPage() : nullptr;
  // DevTools devicePixelRatio emulation""",
                """  const Page* page = frame ? frame->GetPage() : nullptr;
  if (CurrentAccountFingerprint() && frame && page) {
    return page->GetChromeClient()
        .GetOriginalScreenInfo(*frame).device_scale_factor;
  }
  // DevTools devicePixelRatio emulation""")


def apply_wheel(source, once):
    source = once(source,
                  '#include "third_party/blink/renderer/core/frame/local_dom_window.h"',
                  '#include "third_party/blink/renderer/core/frame/local_dom_window.h"\n'
                  '#include "third_party/blink/renderer/core/frame/local_frame.h"\n'
                  '#include "' + FINGERPRINT + '"')
    source = once(source,
                  """          (event.wheel_ticks_x * kTickMultiplier) / window.devicePixelRatio(),
          (event.wheel_ticks_y * kTickMultiplier) / window.devicePixelRatio()),
      delta_x_(-event.DeltaXInRootFrame() / window.devicePixelRatio()),
      delta_y_(-event.DeltaYInRootFrame() / window.devicePixelRatio()),""",
                  """          (event.wheel_ticks_x * kTickMultiplier) /
              DevicePixelRatioForNativeWheel(window),
          (event.wheel_ticks_y * kTickMultiplier) /
              DevicePixelRatioForNativeWheel(window)),
      delta_x_(-event.DeltaXInRootFrame() / DevicePixelRatioForNativeWheel(window)),
      delta_y_(-event.DeltaYInRootFrame() / DevicePixelRatioForNativeWheel(window)),""")
    return once(source,
                """unsigned ConvertDeltaMode(const WebMouseWheelEvent& event) {""",
                """float DevicePixelRatioForNativeWheel(LocalDOMWindow& window) {
  if (CurrentAccountFingerprint() && window.GetFrame()) {
    return window.GetFrame()->LayoutZoomFactor();
  }
  return window.devicePixelRatio();
}

unsigned ConvertDeltaMode(const WebMouseWheelEvent& event) {""")
