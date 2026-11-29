// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#ifndef THIRD_PARTY_BLINK_RENDERER_CORE_MESSAGING_ACCOUNT_CANVAS_BITMAP_IPC_H_
#define THIRD_PARTY_BLINK_RENDERER_CORE_MESSAGING_ACCOUNT_CANVAS_BITMAP_IPC_H_
#include "third_party/blink/public/mojom/messaging/static_bitmap_image.mojom-blink.h"
#include "third_party/blink/renderer/core/core_export.h"
#include "third_party/blink/renderer/platform/graphics/static_bitmap_image.h"
namespace blink {
CORE_EXPORT mojom::blink::SerializedStaticBitmapImagePtr
SerializeAccountCanvasBitmap(scoped_refptr<StaticBitmapImage> image);
CORE_EXPORT scoped_refptr<StaticBitmapImage> DeserializeAccountCanvasBitmap(
    const mojom::blink::AccountCanvasBitmap& wire);
}  // namespace blink
#endif
