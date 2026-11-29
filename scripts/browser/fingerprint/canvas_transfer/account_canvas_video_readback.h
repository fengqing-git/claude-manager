// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#ifndef THIRD_PARTY_BLINK_RENDERER_MODULES_WEBCODECS_ACCOUNT_CANVAS_VIDEO_READBACK_H_
#define THIRD_PARTY_BLINK_RENDERER_MODULES_WEBCODECS_ACCOUNT_CANVAS_VIDEO_READBACK_H_
#include <optional>

#include "base/containers/span.h"
#include "third_party/blink/renderer/modules/modules_export.h"
#include "third_party/blink/renderer/modules/webcodecs/video_frame_layout.h"
#include "ui/gfx/geometry/point.h"
namespace blink {
MODULES_EXPORT bool AccountCanvasVideoReadback(std::optional<gfx::Point> origin,
                                               const gfx::Rect& rect,
                                               const VideoFrameLayout& layout,
                                               base::span<uint8_t> bytes);
}  // namespace blink
#endif
