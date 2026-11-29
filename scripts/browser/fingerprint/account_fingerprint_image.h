// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef THIRD_PARTY_BLINK_RENDERER_PLATFORM_GRAPHICS_ACCOUNT_FINGERPRINT_IMAGE_H_
#define THIRD_PARTY_BLINK_RENDERER_PLATFORM_GRAPHICS_ACCOUNT_FINGERPRINT_IMAGE_H_

#include "third_party/blink/renderer/platform/platform_export.h"
#include "third_party/skia/include/core/SkImage.h"
#include "third_party/skia/include/core/SkPixmap.h"

namespace blink {

PLATFORM_EXPORT bool ApplyAccountFingerprintToPixmap(const SkPixmap& pixels,
                                                     int origin_x = 0,
                                                     int origin_y = 0);

PLATFORM_EXPORT bool CopyPixelsForAccountFingerprint(
    const SkPixmap& source,
    sk_sp<SkImage>* owned_copy);

}  // namespace blink

#endif  // THIRD_PARTY_BLINK_RENDERER_PLATFORM_GRAPHICS_ACCOUNT_FINGERPRINT_IMAGE_H_
