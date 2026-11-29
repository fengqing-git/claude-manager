// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "third_party/blink/renderer/platform/fonts/account_font_policy.h"

#include <array>
#include <cstdint>
#include <string>

#include "third_party/blink/renderer/platform/account_fingerprint.h"

namespace blink {

namespace {

constexpr uint32_t kFontDomain = 0x464e5431;
constexpr std::array<std::string_view, 25> kOptionalFamilies = {
    "american typewriter", "avenir", "avenir next", "avenir next condensed",
    "baskerville", "big caslon", "bradley hand", "brush script mt",
    "chalkboard", "chalkboard se", "chalkduster", "cochin", "copperplate",
    "didot", "futura", "gill sans", "herculanum", "hoefler text", "luminari",
    "marker felt", "noteworthy", "optima", "papyrus", "snell roundhand",
    "trattatello"};

std::string Normalize(std::string_view value) {
  std::string result;
  result.reserve(value.size());
  for (unsigned char character : value) {
    if (character == '-' || character == '_' || character == ' ') {
      continue;
    }
    result.push_back(character >= 'A' && character <= 'Z'
                         ? character + ('a' - 'A')
                         : character);
  }
  return result;
}

}  // namespace

bool AccountAllowsSystemFontFamily(const AccountFingerprint& account,
                                   std::string_view family) {
  if (family.empty() || family.size() > 512) {
    return false;
  }
  const std::string normalized = Normalize(family);
  for (uint32_t index = 0; index < kOptionalFamilies.size(); ++index) {
    if (normalized == Normalize(kOptionalFamilies[index])) {
      return (account.ProfileWord(kFontDomain, index) & 1U) != 0;
    }
  }
  // The source path is checked separately; common system and fallback fonts
  // retain their real shaping and metrics.
  return true;
}

bool AccountAllowsSystemFontPath(std::string_view path,
                                 bool allow_asset_fallback) {
  if (path.size() > 4096 || path.find('\0') != std::string_view::npos ||
      path.find("/../") != std::string_view::npos ||
      path.find("/./") != std::string_view::npos || path.ends_with("/..") ||
      path.ends_with("/.") || path.find("//") != std::string_view::npos) {
    return false;
  }
  if (path.starts_with("/System/Library/Fonts/")) {
    return true;
  }
  if (allow_asset_fallback &&
      (path == kAccountReservedCjkFontAlias ||
       path == kAccountReservedCjkFontPath)) {
    return true;
  }
  constexpr std::string_view kAssetPrefix =
      "/System/Library/AssetsV2/com_apple_MobileAsset_Font";
  if (!allow_asset_fallback || !path.starts_with(kAssetPrefix)) {
    return false;
  }
  const auto version = path.substr(kAssetPrefix.size());
  const size_t slash = version.find('/');
  if (slash == 0 || slash == std::string_view::npos || slash > 3) {
    return false;
  }
  for (char character : version.substr(0, slash)) {
    if (character < '0' || character > '9') {
      return false;
    }
  }
  const auto asset = version.substr(slash + 1);
  const size_t data = asset.find(".asset/AssetData/");
  if (data != 40 && data != 64) {
    return false;
  }
  for (char character : asset.substr(0, data)) {
    if (!((character >= '0' && character <= '9') ||
          (character >= 'a' && character <= 'f'))) {
      return false;
    }
  }
  const auto filename = asset.substr(data + std::string_view(".asset/AssetData/").size());
  return !filename.empty() && filename.find('/') == std::string_view::npos &&
         (filename.ends_with(".ttf") || filename.ends_with(".ttc") ||
          filename.ends_with(".otf"));
}

}  // namespace blink
