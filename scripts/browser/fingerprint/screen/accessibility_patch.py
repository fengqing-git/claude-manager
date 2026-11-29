"""Keep accessibility-synthesized DOM coordinates in the account screen space."""


def apply_source(source, once):
    source = once(
        source,
        '#include "third_party/blink/renderer/core/frame/local_dom_window.h"',
        '#include "third_party/blink/renderer/core/frame/account_screen_input.h"\n'
        '#include "third_party/blink/renderer/core/frame/local_dom_window.h"')
    source = once(
        source,
        '#include "ui/gfx/geometry/point.h"',
        '#include "ui/gfx/geometry/point.h"\n'
        '#include "ui/gfx/geometry/point_f.h"')
    return once(
        source,
        """    // We are only interested in the top left corner.
    gfx::Rect center_rect(frame_center_point.x(), frame_center_point.y(), 1, 1);
    gfx::Point screen_center =
        dom_window->GetFrame()->View()->FrameToScreen(center_rect).origin();

    initializer->setScreenX(
        AdjustForAbsoluteZoom::AdjustInt(screen_center.x(), layout_object));
    initializer->setScreenY(
        AdjustForAbsoluteZoom::AdjustInt(screen_center.y(), layout_object));""",
        """    LocalFrame* frame = dom_window->GetFrame();
    if (const auto* account = CurrentAccountFingerprint();
        account && frame->GetPage()->IsOrdinary()) {
      const gfx::PointF screen_point = AccountScreenPoint(
          *account, *frame, gfx::PointF(root_frame_center));
      initializer->setScreenX(screen_point.x());
      initializer->setScreenY(screen_point.y());
    } else {
      // We are only interested in the top left corner.
      gfx::Rect center_rect(frame_center_point.x(), frame_center_point.y(), 1, 1);
      gfx::Point screen_center =
          dom_window->GetFrame()->View()->FrameToScreen(center_rect).origin();

      initializer->setScreenX(
          AdjustForAbsoluteZoom::AdjustInt(screen_center.x(), layout_object));
      initializer->setScreenY(
          AdjustForAbsoluteZoom::AdjustInt(screen_center.y(), layout_object));
    }""")
