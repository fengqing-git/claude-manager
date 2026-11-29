// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "third_party/blink/renderer/platform/fonts/account_font_policy.h"

#include <array>
#include <string>

#include "build/build_config.h"
#include "testing/gtest/include/gtest/gtest.h"
#include "third_party/blink/renderer/platform/account_fingerprint.h"

#if BUILDFLAG(IS_MAC)
#include <CoreText/CoreText.h>

#include "base/apple/scoped_cftyperef.h"
#include "base/strings/sys_string_conversions.h"
#endif

namespace blink {
namespace {

std::array<uint8_t, 32> Seed(uint8_t value) {
  std::array<uint8_t, 32> seed = {};
  seed.fill(value);
  return seed;
}

TEST(AccountFontPolicyTest, SystemPathsRequireExactDirectoryBoundaries) {
  EXPECT_TRUE(AccountAllowsSystemFontPath("/System/Library/Fonts/SFNS.ttf"));
  EXPECT_TRUE(AccountAllowsSystemFontPath(
      "/System/Library/Fonts/Supplemental/Arial.ttf"));
  for (std::string path : {
           "/Library/Fonts/Private.ttf", "/Users/test/Library/Fonts/Private.ttf",
           "/System/Library/Fonts-private/Private.ttf",
           "/System/Library/Fonts/../Private.ttf",
           "/System/Library/Fonts/./Private.ttf", "/System/Library/Fonts/..",
           "/System/Library/Fonts/.", "System/Library/Fonts/SFNS.ttf"}) {
    EXPECT_FALSE(AccountAllowsSystemFontPath(path)) << path;
  }
  EXPECT_FALSE(AccountAllowsSystemFontPath(
      std::string("/System/Library/Fonts/A\0.ttf", 28)));
  EXPECT_FALSE(AccountAllowsSystemFontPath(std::string(4097, 'a')));
}

TEST(AccountFontPolicyTest, EssentialShapingAndLanguageFallbackFamiliesRemain) {
  const AccountFingerprint account(Seed(1));
  for (auto family : {"Times", "Arial", "Helvetica", "Lucida Grande",
                      ".SFNS", "Apple Color Emoji", "PingFang TC",
                      ".PingFang UI TC", "Hiragino Sans", "Geeza Pro",
                      "LastResort"}) {
    EXPECT_TRUE(AccountAllowsSystemFontFamily(account, family)) << family;
  }
  EXPECT_FALSE(AccountAllowsSystemFontFamily(account, ""));
  EXPECT_FALSE(AccountAllowsSystemFontFamily(account, std::string(513, 'a')));
}

TEST(AccountFontPolicyTest, ManagedAssetsAreOnlyAvailableForActualFallback) {
  const std::string asset =
      "/System/Library/AssetsV2/com_apple_MobileAsset_Font8/" +
      std::string(40, 'a') + ".asset/AssetData/Yuanti.ttc";
  EXPECT_FALSE(AccountAllowsSystemFontPath(asset));
  EXPECT_TRUE(AccountAllowsSystemFontPath(asset, true));
  EXPECT_FALSE(AccountAllowsSystemFontPath(
      "/System/Library/AssetsV2/com_apple_MobileAsset_Fontx/" +
          std::string(40, 'a') + ".asset/AssetData/Private.ttf",
      true));
  EXPECT_FALSE(AccountAllowsSystemFontPath(
      "/System/Library/AssetsV2/com_apple_MobileAsset_Font8/private.asset/"
      "AssetData/Private.ttf", true));
  EXPECT_FALSE(AccountAllowsSystemFontPath(
      "/System/Library/AssetsV2/com_apple_MobileAsset_Font8/" +
          std::string(40, 'a') + ".asset/AssetData/nested/Private.ttf", true));
}

TEST(AccountFontPolicyTest, OptionalFamilyAliasesHaveOneStableDecision) {
  const AccountFingerprint account(Seed(1));
  const bool selection = AccountAllowsSystemFontFamily(account, "Avenir Next");
  EXPECT_EQ(selection, AccountAllowsSystemFontFamily(account, "AVENIR NEXT"));
  EXPECT_EQ(selection, AccountAllowsSystemFontFamily(account, "Avenir-Next"));
  EXPECT_EQ(selection, AccountAllowsSystemFontFamily(account, "Avenir_Next"));
  EXPECT_EQ(selection, AccountAllowsSystemFontFamily(account, "Avenir Next"));
}

TEST(AccountFontPolicyTest, ReservedSystemUIFontIsOnlyAvailableForFallback) {
  for (auto path : {kAccountReservedCjkFontAlias, kAccountReservedCjkFontPath}) {
    EXPECT_FALSE(AccountAllowsSystemFontPath(path)) << path;
    EXPECT_TRUE(AccountAllowsSystemFontPath(path, true)) << path;
  }
  for (std::string path : {
           "/System/Library/PrivateFrameworks/FontServices.framework/Resources/"
           "Reserved/Private.ttf",
           "/System/Library/PrivateFrameworks/FontServices.framework/Resources/"
           "Reserved/PingFangUI.ttc/private.ttf",
           "/System/Library/PrivateFrameworks/FontServices.framework/Resources/"
           "Reserved/PingFangUI-private.ttc",
           "/System/Library/PrivateFrameworks/FontServices.framework/Resources/"
           "Reserved/../Reserved/PingFangUI.ttc",
           "/System/Library/PrivateFrameworks/FontServices.framework/Versions/B/"
           "Resources/Reserved/PingFangUI.ttc",
           "/Library/PrivateFrameworks/FontServices.framework/Resources/Reserved/"
           "PingFangUI.ttc"}) {
    EXPECT_FALSE(AccountAllowsSystemFontPath(path, true)) << path;
  }
}

#if BUILDFLAG(IS_MAC)
TEST(AccountFontPolicyTest, RealSystemUICjkFallbackHasAllowedGlyphSource) {
  base::apple::ScopedCFTypeRef<CTFontRef> system_font(
      CTFontCreateUIFontForLanguage(kCTFontUIFontSystem, 18,
                                   CFSTR("zh-Hant-TW")));
  ASSERT_TRUE(system_font);
  constexpr std::array<UniChar, 4> characters = {0x7e41, 0x700f, 0x5e33, 0x6f22};
  base::apple::ScopedCFTypeRef<CFStringRef> sample(CFStringCreateWithCharacters(
      kCFAllocatorDefault, characters.data(), characters.size()));
  ASSERT_TRUE(sample);
  base::apple::ScopedCFTypeRef<CTFontRef> fallback(CTFontCreateForString(
      system_font.get(), sample.get(), CFRangeMake(0, characters.size())));
  ASSERT_TRUE(fallback);
  std::array<CGGlyph, characters.size()> glyphs = {};
  ASSERT_TRUE(CTFontGetGlyphsForCharacters(
      fallback.get(), characters.data(), glyphs.data(), characters.size()));
  for (CGGlyph glyph : glyphs) {
    EXPECT_NE(glyph, 0);
  }
  base::apple::ScopedCFTypeRef<CFTypeRef> location(
      CTFontCopyAttribute(fallback.get(), kCTFontURLAttribute));
  ASSERT_TRUE(location);
  ASSERT_EQ(CFGetTypeID(location.get()), CFURLGetTypeID());
  base::apple::ScopedCFTypeRef<CFStringRef> path(CFURLCopyFileSystemPath(
      static_cast<CFURLRef>(location.get()), kCFURLPOSIXPathStyle));
  ASSERT_TRUE(path);
  const std::string filename = base::SysCFStringRefToUTF8(path.get());
  EXPECT_TRUE(AccountAllowsSystemFontPath(filename, true)) << filename;
  if (filename == kAccountReservedCjkFontAlias ||
      filename == kAccountReservedCjkFontPath) {
    EXPECT_FALSE(AccountAllowsSystemFontPath(filename));
  }
}
#endif

TEST(AccountFontPolicyTest, DifferentAccountsProduceDifferentOptionalSets) {
  const AccountFingerprint first(Seed(1));
  const AccountFingerprint second(Seed(2));
  bool different = false;
  for (auto family : {"Avenir", "Baskerville", "Big Caslon", "Bradley Hand",
                      "Chalkboard", "Cochin", "Copperplate", "Didot", "Futura",
                      "Gill Sans", "Hoefler Text", "Luminari", "Marker Felt",
                      "Noteworthy", "Optima", "Papyrus", "Snell Roundhand"}) {
    different |= AccountAllowsSystemFontFamily(first, family) !=
                  AccountAllowsSystemFontFamily(second, family);
  }
  EXPECT_TRUE(different);
}

}  // namespace
}  // namespace blink
