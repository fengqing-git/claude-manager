// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef THIRD_PARTY_BLINK_RENDERER_PLATFORM_FONTS_ACCOUNT_FONT_NAMES_H_
#define THIRD_PARTY_BLINK_RENDERER_PLATFORM_FONTS_ACCOUNT_FONT_NAMES_H_

#include <optional>

#include "third_party/blink/renderer/platform/platform_export.h"
#include "third_party/blink/renderer/platform/wtf/text/wtf_string.h"

struct hb_face_t;

namespace blink {

class FontPlatformData;

struct AccountFontNames {
  String family;
  String full_name;
  String style;
};

PLATFORM_EXPORT std::optional<AccountFontNames> ReadAccountEnglishFontNames(
    hb_face_t* face);
PLATFORM_EXPORT std::optional<AccountFontNames> AccountEnglishFontNames(
    const FontPlatformData& platform_data);

}  // namespace blink

#endif  // THIRD_PARTY_BLINK_RENDERER_PLATFORM_FONTS_ACCOUNT_FONT_NAMES_H_
