// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef THIRD_PARTY_BLINK_RENDERER_CORE_FRAME_ACCOUNT_SCREEN_INPUT_H_
#define THIRD_PARTY_BLINK_RENDERER_CORE_FRAME_ACCOUNT_SCREEN_INPUT_H_

#include "third_party/blink/renderer/core/frame/local_frame.h"
#include "third_party/blink/renderer/core/frame/local_frame_view.h"
#include "third_party/blink/renderer/core/frame/visual_viewport.h"
#include "third_party/blink/renderer/core/frame/web_frame_widget_impl.h"
#include "third_party/blink/renderer/core/layout/geometry/transform_state.h"
#include "third_party/blink/renderer/core/page/page.h"
#include "third_party/blink/renderer/platform/account_screen_profile.h"

namespace blink {

inline gfx::PointF AccountScreenPoint(const AccountFingerprint& account,
                                     LocalFrame& frame,
                                     const gfx::PointF& root_point) {
  LocalFrame& root = frame.LocalFrameRoot();
  CHECK(root.GetPage()->IsOrdinary());
  auto* widget = root.GetWidgetForLocalRoot();
  CHECK(widget);
  gfx::PointF viewport_point = root_point;
  if (root.IsOutermostMainFrame()) {
    viewport_point = root.GetPage()->GetVisualViewport().RootFrameToViewport(
        viewport_point);
  } else {
    TransformState state(TransformState::kApplyTransformDirection, root_point);
    root.View()->MapLocalToRemoteMainFrame(
        state, /*apply_remote_main_frame_scroll_offset=*/true);
    state.Flatten();
    viewport_point = state.LastPlanarPoint();
  }
  const float native_scale = widget->GetOriginalScreenInfo().device_scale_factor;
  viewport_point.Scale(1.f / native_scale);
  const auto profile = AccountScreen(account);
  const bool fullscreen =
      widget->WindowRect().height() == profile.height;
  const auto origin = profile.view_rect(fullscreen).origin();
  viewport_point.Offset(origin.x(), origin.y());
  return viewport_point;
}

}  // namespace blink

#endif  // THIRD_PARTY_BLINK_RENDERER_CORE_FRAME_ACCOUNT_SCREEN_INPUT_H_
