// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "third_party/blink/renderer/modules/webcodecs/account_canvas_video_readback.h"

#include "media/base/video_frame_metadata.h"
#include "third_party/blink/renderer/platform/graphics/account_canvas_transfer.h"
namespace blink {
bool AccountCanvasVideoReadback(std::optional<gfx::Point> origin,
                                const gfx::Rect& rect,
                                const VideoFrameLayout& layout,
                                base::span<uint8_t> bytes) {
  if (!origin) {
    return true;
  }
  const auto positioned =
      media::OffsetAccountCanvasOrigin(*origin, rect.origin());
  if (!positioned || rect.IsEmpty() || layout.NumPlanes() != 1 ||
      layout.Size() > bytes.size()) {
    return false;
  }
  SkColorType type;
  bool opaque = false;
  switch (layout.Format()) {
    case media::PIXEL_FORMAT_ARGB:
      type = kBGRA_8888_SkColorType;
      break;
    case media::PIXEL_FORMAT_ABGR:
      type = kRGBA_8888_SkColorType;
      break;
    case media::PIXEL_FORMAT_XRGB:
      type = kBGRA_8888_SkColorType;
      opaque = true;
      break;
    case media::PIXEL_FORMAT_XBGR:
      type = kRGBA_8888_SkColorType;
      opaque = true;
      break;
    case media::PIXEL_FORMAT_RGBAF16:
      type = kRGBA_F16_SkColorType;
      break;
    default:
      return false;
  }
  const auto offset = layout.Offset(0);
  if (offset > bytes.size()) {
    return false;
  }
  SkPixmap pixels(
      SkImageInfo::Make(rect.width(), rect.height(), type,
                        opaque ? kOpaque_SkAlphaType : kUnpremul_SkAlphaType),
      bytes.subspan(offset).data(), layout.Stride(0));
  return AccountCanvasExportReadback(pixels, bytes.subspan(offset).size(),
                                     *positioned, opaque);
}
}  // namespace blink
