// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef THIRD_PARTY_BLINK_RENDERER_PLATFORM_FONTS_ACCOUNT_FONT_POLICY_H_
#define THIRD_PARTY_BLINK_RENDERER_PLATFORM_FONTS_ACCOUNT_FONT_POLICY_H_

#include <string_view>

#include "third_party/blink/renderer/platform/platform_export.h"

namespace blink {

class AccountFingerprint;

inline constexpr std::string_view kAccountReservedCjkFontAlias =
    "/System/Library/PrivateFrameworks/FontServices.framework/Resources/Reserved/"
    "PingFangUI.ttc";
inline constexpr std::string_view kAccountReservedCjkFontPath =
    "/System/Library/PrivateFrameworks/FontServices.framework/Versions/A/Resources/"
    "Reserved/PingFangUI.ttc";

PLATFORM_EXPORT bool AccountAllowsSystemFontFamily(
    const AccountFingerprint& account,
    std::string_view family);

PLATFORM_EXPORT bool AccountAllowsSystemFontPath(std::string_view path,
                                                bool allow_asset_fallback = false);

}  // namespace blink

#endif  // THIRD_PARTY_BLINK_RENDERER_PLATFORM_FONTS_ACCOUNT_FONT_POLICY_H_
