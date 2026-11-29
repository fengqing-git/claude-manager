// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#ifndef THIRD_PARTY_BLINK_RENDERER_PLATFORM_GRAPHICS_ACCOUNT_CANVAS_TRANSFER_H_
#define THIRD_PARTY_BLINK_RENDERER_PLATFORM_GRAPHICS_ACCOUNT_CANVAS_TRANSFER_H_
#include <optional>

#include "third_party/blink/renderer/platform/graphics/static_bitmap_image.h"
#include "third_party/blink/renderer/platform/platform_export.h"
#include "third_party/skia/include/core/SkPixmap.h"
namespace media {
class VideoFrame;
}
namespace blink {
PLATFORM_EXPORT scoped_refptr<StaticBitmapImage> AccountCanvasExportSnapshot(
    scoped_refptr<StaticBitmapImage> source);
PLATFORM_EXPORT scoped_refptr<StaticBitmapImage> AccountCanvasFrameSnapshot(
    scoped_refptr<StaticBitmapImage> source);
PLATFORM_EXPORT bool AccountCanvasExportReadback(
    const SkPixmap& pixels,
    size_t available_bytes,
    std::optional<gfx::Point> origin,
    bool opaque_x = false);
PLATFORM_EXPORT void AccountCanvasTagVideoSnapshot(
    StaticBitmapImage* image,
    const media::VideoFrame& frame);
}  // namespace blink
#endif
