// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef THIRD_PARTY_BLINK_RENDERER_PLATFORM_FONTS_MAC_ACCOUNT_FONT_SOURCE_MAC_H_
#define THIRD_PARTY_BLINK_RENDERER_PLATFORM_FONTS_MAC_ACCOUNT_FONT_SOURCE_MAC_H_

#include <CoreText/CoreText.h>

#include "third_party/blink/renderer/platform/platform_export.h"

namespace blink {

PLATFORM_EXPORT bool AccountTrustedSystemFont(CTFontRef font,
                                               bool allow_asset_fallback);

}  // namespace blink

#endif  // THIRD_PARTY_BLINK_RENDERER_PLATFORM_FONTS_MAC_ACCOUNT_FONT_SOURCE_MAC_H_
