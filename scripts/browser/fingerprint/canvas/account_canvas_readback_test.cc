// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "third_party/blink/renderer/platform/account_fingerprint.h"

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <cstdint>
#include <vector>

#include "testing/gtest/include/gtest/gtest.h"

namespace blink {
namespace {

std::array<uint8_t, 32> CanvasSeed(uint8_t value) {
  std::array<uint8_t, 32> seed;
  seed.fill(value);
  return seed;
}

std::vector<uint8_t> CanvasPixels(unsigned count, uint8_t alpha) {
  std::vector<uint8_t> result;
  for (unsigned index = 0; index < count; ++index) {
    result.insert(result.end(), {120, 134, 200, alpha});
  }
  return result;
}

template <typename T>
std::vector<uint8_t> Components(const std::vector<T>& values) {
  std::vector<uint8_t> result;
  for (T value : values) {
    const auto bytes = std::bit_cast<std::array<uint8_t, sizeof(T)>>(value);
    result.insert(result.end(), bytes.begin(), bytes.end());
  }
  return result;
}

TEST(AccountCanvasReadbackTest, OpaqueOutputMatchesTheVersionOneAlgorithm) {
  AccountFingerprint account(CanvasSeed(1));
  auto legacy = CanvasPixels(64, 255);
  auto general = legacy;
  ASSERT_TRUE(account.PerturbOpaqueRgba8(legacy, 16, 4, 64, false));
  ASSERT_TRUE(account.PerturbCanvasPixels(general, 16, 4, 64,
                                          AccountCanvasPixelFormat::kRgba8));
  EXPECT_EQ(legacy, general);
}

TEST(AccountCanvasReadbackTest, TranslucentOutputIsStableDistinctAndCropped) {
  AccountFingerprint first(CanvasSeed(2)), second(CanvasSeed(3));
  auto full = CanvasPixels(64, 128);
  auto other = full;
  auto crop = CanvasPixels(8, 128);
  ASSERT_TRUE(first.PerturbCanvasPixels(full, 16, 4, 64,
                                        AccountCanvasPixelFormat::kRgba8));
  ASSERT_TRUE(second.PerturbCanvasPixels(other, 16, 4, 64,
                                         AccountCanvasPixelFormat::kRgba8));
  EXPECT_NE(full, other);
  const auto stable = full;
  ASSERT_TRUE(first.PerturbCanvasPixels(full, 16, 4, 64,
                                        AccountCanvasPixelFormat::kRgba8));
  EXPECT_EQ(full, stable);
  ASSERT_TRUE(first.PerturbCanvasPixels(
      crop, 8, 1, 32, AccountCanvasPixelFormat::kRgba8, false, 5, 2));
  EXPECT_TRUE(
      std::equal(crop.begin(), crop.end(), full.begin() + 2 * 64 + 5 * 4));
}

TEST(AccountCanvasReadbackTest, EveryAlphaPreservesAlphaAndRepresentableColor) {
  AccountFingerprint account(CanvasSeed(4));
  for (unsigned alpha = 1; alpha <= 255; ++alpha) {
    auto image = CanvasPixels(256, static_cast<uint8_t>(alpha));
    for (unsigned x = 0; x < 256; ++x) {
      image[x * 4] = static_cast<uint8_t>(x);
    }
    const auto original = image;
    ASSERT_TRUE(account.PerturbCanvasPixels(image, 256, 1, 1024,
                                            AccountCanvasPixelFormat::kRgba8));
    const auto first_read = image;
    ASSERT_TRUE(account.PerturbCanvasPixels(image, 256, 1, 1024,
                                            AccountCanvasPixelFormat::kRgba8));
    EXPECT_EQ(first_read, image) << alpha;
    for (unsigned x = 0; x < 256; ++x) {
      EXPECT_EQ(image[x * 4 + 3], alpha);
      const int before = (unsigned{original[x * 4]} * alpha + 127) / 255;
      const int after = (unsigned{image[x * 4]} * alpha + 127) / 255;
      EXPECT_LE(std::abs(after - before), 1) << alpha << ',' << x;
    }
  }
}

TEST(AccountCanvasReadbackTest,
     TransparentPixelsPaddingAndInvalidLayoutsStayIntact) {
  AccountFingerprint account(CanvasSeed(5));
  std::vector<uint8_t> image(24, 47);
  for (size_t offset : {size_t{0}, size_t{4}, size_t{16}, size_t{20}}) {
    std::copy_n(std::array<uint8_t, 4>{120, 134, 200, 0}.begin(), 4,
                image.begin() + offset);
  }
  const auto original = image;
  ASSERT_TRUE(account.PerturbCanvasPixels(image, 2, 2, 16,
                                          AccountCanvasPixelFormat::kRgba8));
  EXPECT_EQ(image, original);
  EXPECT_FALSE(account.PerturbCanvasPixels(image, 4, 2, 16,
                                           AccountCanvasPixelFormat::kRgba8));
  EXPECT_FALSE(account.PerturbCanvasPixels(image, 2, 2, 7,
                                           AccountCanvasPixelFormat::kRgba8));
  EXPECT_FALSE(account.PerturbCanvasPixels(
      image, 2, 2, 16, static_cast<AccountCanvasPixelFormat>(255)));
  EXPECT_EQ(image, original);
}

TEST(AccountCanvasReadbackTest,
     HalfFloatHdrValuesAlphaAndSpecialValuesStayValid) {
  AccountFingerprint first(CanvasSeed(6)), second(CanvasSeed(7));
  std::vector<uint16_t> values;
  for (unsigned index = 0; index < 64; ++index) {
    values.insert(values.end(), {0x3555, 0xc555, 0x7bff, 0x3800});
  }
  auto a = Components(values), b = a;
  ASSERT_TRUE(first.PerturbCanvasPixels(a, 16, 4, 128,
                                        AccountCanvasPixelFormat::kRgbaF16));
  ASSERT_TRUE(second.PerturbCanvasPixels(b, 16, 4, 128,
                                         AccountCanvasPixelFormat::kRgbaF16));
  EXPECT_NE(a, b);
  const auto stable = a;
  ASSERT_TRUE(first.PerturbCanvasPixels(a, 16, 4, 128,
                                        AccountCanvasPixelFormat::kRgbaF16));
  EXPECT_EQ(a, stable);
  for (size_t index = 0; index < values.size(); ++index) {
    std::array<uint8_t, 2> bits = {a[index * 2], a[index * 2 + 1]};
    const uint16_t result = std::bit_cast<uint16_t>(bits);
    EXPECT_EQ(result & 0xfffe, values[index] & 0xfffe);
    if (index % 4 == 3)
      EXPECT_EQ(result, values[index]);
  }
  auto special = Components<uint16_t>(
      {0, 0x0001, 0x7c00, 0x3c00, 0x7e55, 0x8000, 0xfc00, 0x3c00});
  const auto unchanged = special;
  ASSERT_TRUE(first.PerturbCanvasPixels(special, 2, 1, 16,
                                        AccountCanvasPixelFormat::kRgbaF16));
  EXPECT_EQ(special, unchanged);
}

TEST(AccountCanvasReadbackTest, Float32PreservesRangeAndChangesAtMostOneUlp) {
  AccountFingerprint account(CanvasSeed(8));
  std::vector<float> values;
  for (unsigned index = 0; index < 64; ++index) {
    values.insert(values.end(), {0.125f, -2.5f, 32768.0f, 0.5f});
  }
  auto image = Components(values);
  ASSERT_TRUE(account.PerturbCanvasPixels(image, 16, 4, 256,
                                          AccountCanvasPixelFormat::kRgbaF32));
  for (size_t index = 0; index < values.size(); ++index) {
    std::array<uint8_t, 4> bytes;
    std::copy_n(image.begin() + index * 4, 4, bytes.begin());
    const uint32_t actual = std::bit_cast<uint32_t>(bytes);
    const uint32_t original = std::bit_cast<uint32_t>(values[index]);
    EXPECT_EQ(actual & ~1u, original & ~1u);
    if (index % 4 == 3)
      EXPECT_EQ(actual, original);
  }
}

TEST(AccountCanvasReadbackTest,
     VersionTwoKeepsEveryPixelFormatAndPaddingExact) {
  const AccountFingerprint account(CanvasSeed(9), 2);
  for (const auto format :
       {AccountCanvasPixelFormat::kRgba8, AccountCanvasPixelFormat::kRgbaF16,
        AccountCanvasPixelFormat::kRgbaF16Norm,
        AccountCanvasPixelFormat::kRgbaF32}) {
    const size_t pixel_bytes = format == AccountCanvasPixelFormat::kRgba8 ? 4
                               : format == AccountCanvasPixelFormat::kRgbaF32
                                   ? 16
                                   : 8;
    const size_t row_bytes = 3 * pixel_bytes + 7;
    std::vector<uint8_t> image(2 * row_bytes, 0xa5);
    for (size_t index = 0; index < image.size(); ++index) {
      image[index] = static_cast<uint8_t>(index * 37);
    }
    const auto original = image;
    ASSERT_TRUE(account.PerturbCanvasPixels(image, 3, 2, row_bytes, format));
    ASSERT_TRUE(account.PerturbCanvasPixels(image, 3, 2, row_bytes, format,
                                            false, 5, 2));
    EXPECT_EQ(image, original);
    EXPECT_FALSE(
        account.PerturbCanvasPixels(image, 3, 2, pixel_bytes * 3 - 1, format));
    EXPECT_FALSE(account.PerturbCanvasPixels(image, 3, 3, row_bytes, format));
    EXPECT_EQ(image, original);
  }
}

TEST(AccountCanvasReadbackTest, VersionTwoStillRejectsInvalidFormats) {
  const AccountFingerprint account(CanvasSeed(10), 2);
  auto bytes = CanvasPixels(8, 128);
  const auto original = bytes;
  ASSERT_TRUE(account.PerturbCanvasPixels(
      bytes, 4, 2, 16, AccountCanvasPixelFormat::kRgba8, true));
  EXPECT_FALSE(account.PerturbCanvasPixels(
      bytes, 1, 1, 16, AccountCanvasPixelFormat::kRgbaF32, true));
  EXPECT_FALSE(account.PerturbCanvasPixels(
      bytes, 1, 1, 16, static_cast<AccountCanvasPixelFormat>(255)));
  EXPECT_FALSE(account.PerturbCanvasPixels(bytes, -1, 1, 16,
                                           AccountCanvasPixelFormat::kRgba8));
  EXPECT_EQ(bytes, original);
}

}  // namespace
}  // namespace blink
