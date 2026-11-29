// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "third_party/blink/renderer/platform/account_device_profile.h"
#include "third_party/blink/renderer/platform/graphics/account_gpu_profile.h"

#include <algorithm>
#include <array>
#include <bit>
#include <limits>
#include <set>
#include <vector>

#include "testing/gtest/include/gtest/gtest.h"

namespace blink {
namespace {

std::array<uint8_t, 32> Seed(uint8_t value) {
  std::array<uint8_t, 32> seed;
  seed.fill(value);
  return seed;
}

std::vector<uint8_t> Image(int width, int height, uint8_t alpha = 128) {
  std::vector<uint8_t> bytes(static_cast<size_t>(width) * height * 4);
  for (size_t index = 0; index < bytes.size(); index += 4) {
    bytes[index] = 80;
    bytes[index + 1] = 122;
    bytes[index + 2] = 194;
    bytes[index + 3] = alpha;
  }
  return bytes;
}

TEST(AccountDeviceProfileTest,
     CpuCountsAreStableAndBoundedByAvailableHardware) {
  std::set<unsigned> counts;
  for (uint8_t seed = 0; seed < 32; ++seed) {
    const AccountFingerprint profile(Seed(seed));
    counts.insert(AccountHardwareConcurrency(profile, 32));
    for (unsigned available = 1; available <= 64; ++available) {
      const unsigned first = AccountHardwareConcurrency(profile, available);
      EXPECT_EQ(first, AccountHardwareConcurrency(profile, available));
      EXPECT_GE(first, 1u);
      EXPECT_LE(first, available);
    }
  }
  EXPECT_GT(counts.size(), 1u);
}

TEST(AccountDeviceProfileTest, GpuBytesAreStableDistinctAndIdempotent) {
  const AccountFingerprint first(Seed(3));
  const AccountFingerprint second(Seed(4));
  auto a = Image(16, 4);
  auto repeated = a;
  auto b = a;
  ASSERT_TRUE(ApplyAccountGpuReadback(first, a, 16, 4, 64, 0, 0, false));
  ASSERT_TRUE(ApplyAccountGpuReadback(first, repeated, 16, 4, 64, 0, 0, false));
  ASSERT_TRUE(ApplyAccountGpuReadback(second, b, 16, 4, 64, 0, 0, false));
  EXPECT_EQ(a, repeated);
  EXPECT_NE(a, b);
  ASSERT_TRUE(ApplyAccountGpuReadback(first, repeated, 16, 4, 64, 0, 0, false));
  EXPECT_EQ(a, repeated);
  for (size_t index = 3; index < a.size(); index += 4) {
    EXPECT_EQ(a[index], 128);
  }
}

TEST(AccountDeviceProfileTest, GpuCropUsesFramebufferCoordinates) {
  const AccountFingerprint profile(Seed(9));
  auto full = Image(16, 4);
  auto crop = Image(5, 2);
  ASSERT_TRUE(ApplyAccountGpuReadback(profile, full, 16, 4, 64, 0, 0, false));
  ASSERT_TRUE(ApplyAccountGpuReadback(profile, crop, 5, 2, 20, 6, 1, false));
  for (size_t y = 0; y < 2; ++y) {
    for (size_t x = 0; x < 20; ++x) {
      EXPECT_EQ(crop[y * 20 + x], full[(y + 1) * 64 + 24 + x]);
    }
  }
}

TEST(AccountDeviceProfileTest, GpuPaddingAndEmptyPixelsArePreserved) {
  const AccountFingerprint profile(Seed(8));
  auto padded = std::vector<uint8_t>(40, 0xa5);
  auto pixels = Image(2, 2, 0);
  std::copy_n(pixels.begin(), 8, padded.begin());
  std::copy_n(pixels.begin() + 8, 8, padded.begin() + 16);
  ASSERT_TRUE(ApplyAccountGpuReadback(profile, padded, 2, 2, 16, 0, 0, false));
  for (size_t index = 8; index < 16; ++index) {
    EXPECT_EQ(padded[index], 0xa5);
  }
  for (size_t index = 24; index < padded.size(); ++index) {
    EXPECT_EQ(padded[index], 0xa5);
  }
  std::array<uint8_t, 16> empty = {};
  const auto original = empty;
  ASSERT_TRUE(ApplyAccountGpuReadback(profile, empty, 2, 2, 8, 0, 0, false));
  EXPECT_EQ(empty, original);
}

TEST(AccountDeviceProfileTest, InvalidGpuLayoutsNeverWrite) {
  const AccountFingerprint profile(Seed(3));
  auto pixels = Image(4, 2);
  const auto original = pixels;
  EXPECT_FALSE(ApplyAccountGpuReadback(profile, pixels, 4, 2, 15, 0, 0, false));
  EXPECT_FALSE(ApplyAccountGpuReadback(profile, pixels, 4, 3, 16, 0, 0, false));
  EXPECT_FALSE(ApplyAccountGpuReadback(profile, pixels, 0, 2, 16, 0, 0, false));
  EXPECT_FALSE(ApplyAccountGpuReadback(profile, pixels, 4, 2, 16, 0, 0, true));
  EXPECT_EQ(pixels, original);
}

TEST(AccountDeviceProfileTest,
     PackedGpuReadbackPreservesPrefixPaddingAndSuffix) {
  const AccountFingerprint profile(Seed(12));
  const auto original_pixels = Image(3, 2);
  auto expected_pixels = original_pixels;
  ASSERT_TRUE(ApplyAccountGpuReadback(profile, expected_pixels, 3, 2, 12, 7, 11,
                                      false));
  std::vector<uint8_t> packed(60, 0xa5);
  std::copy_n(original_pixels.begin(), 12, packed.begin() + 8);
  std::copy_n(original_pixels.begin() + 12, 12, packed.begin() + 32);
  const auto original = packed;
  ASSERT_TRUE(ApplyAccountPackedGpuReadback(profile, packed, 3, 2, 24, 8, 7, 11,
                                            false));
  for (size_t index = 0; index < packed.size(); ++index) {
    if (index >= 8 && index < 20) {
      EXPECT_EQ(packed[index], expected_pixels[index - 8]);
    } else if (index >= 32 && index < 44) {
      EXPECT_EQ(packed[index], expected_pixels[index - 20]);
    } else {
      EXPECT_EQ(packed[index], original[index]);
    }
  }
}

TEST(AccountDeviceProfileTest, InvalidPackedGpuRangeNeverWrites) {
  const AccountFingerprint profile(Seed(9));
  auto pixels = Image(3, 2);
  const auto original = pixels;
  EXPECT_FALSE(
      ApplyAccountPackedGpuReadback(profile, pixels, 3, 2, 12, 1, 0, 0, false));
  EXPECT_FALSE(ApplyAccountPackedGpuReadback(profile, pixels, 3, 2, 12, 25, 0,
                                             0, false));
  EXPECT_FALSE(ApplyAccountPackedGpuReadback(profile, pixels, 3, 2,
                                             std::numeric_limits<size_t>::max(),
                                             0, 0, 0, false));
  EXPECT_EQ(pixels, original);
}

TEST(AccountDeviceProfileTest, GpuFloatSamplesRetainAlphaAndExceptionalValues) {
  const AccountFingerprint profile(Seed(5));
  std::array<float, 8> values = {0.25f,
                                 0.5f,
                                 0.75f,
                                 0.5f,
                                 0.0f,
                                 std::numeric_limits<float>::infinity(),
                                 std::bit_cast<float>(uint32_t{0x7fc00001}),
                                 1.0f};
  auto bytes = std::bit_cast<std::array<uint8_t, sizeof(values)>>(values);
  const auto original = bytes;
  ASSERT_TRUE(ApplyAccountGpuReadback(profile, bytes, 2, 1, 32, 0, 0, true));
  EXPECT_NE(bytes, original);
  const auto once = bytes;
  ASSERT_TRUE(ApplyAccountGpuReadback(profile, bytes, 2, 1, 32, 0, 0, true));
  EXPECT_EQ(bytes, once);
  for (size_t index = 12; index < 16; ++index) {
    EXPECT_EQ(bytes[index], original[index]);
  }
  for (size_t index = 16; index < bytes.size(); ++index) {
    EXPECT_EQ(bytes[index], original[index]);
  }
}

TEST(AccountDeviceProfileTest, CoordinateOverflowDoesNotWrite) {
  const AccountFingerprint profile(Seed(7));
  auto image = Image(2, 2);
  const auto original = image;
  ASSERT_TRUE(ApplyAccountGpuReadback(
      profile, image, 2, 2, 8, std::numeric_limits<int64_t>::max(),
      std::numeric_limits<int64_t>::max(), false));
  EXPECT_EQ(image, original);
}

TEST(AccountDeviceProfileTest, VersionTwoGpuBytesAndFloatsRemainBitExact) {
  const AccountFingerprint profile(Seed(7), 2);
  for (bool floating : {false, true}) {
    const size_t pixel_bytes = floating ? 16 : 4;
    const size_t row_bytes = 3 * pixel_bytes + 9;
    std::vector<uint8_t> bytes(2 * row_bytes + 13);
    for (size_t index = 0; index < bytes.size(); ++index) {
      bytes[index] = static_cast<uint8_t>(index * 37);
    }
    const auto original = bytes;
    ASSERT_TRUE(ApplyAccountGpuReadback(profile, bytes, 3, 2, row_bytes, 0, 0,
                                        floating));
    ASSERT_TRUE(ApplyAccountPackedGpuReadback(profile, bytes, 3, 2, row_bytes,
                                              7, 3, 5, floating));
    EXPECT_EQ(bytes, original);
    EXPECT_FALSE(ApplyAccountGpuReadback(profile, bytes, 3, 2,
                                         3 * pixel_bytes - 1, 0, 0, floating));
    EXPECT_FALSE(ApplyAccountPackedGpuReadback(
        profile, bytes, 3, 2, 3 * pixel_bytes - 1, 7, 0, 0, floating));
    EXPECT_FALSE(ApplyAccountPackedGpuReadback(profile, bytes, 3, 2, row_bytes,
                                               bytes.size(), 0, 0, floating));
    EXPECT_FALSE(ApplyAccountPackedGpuReadback(
        profile, bytes, 3, 2, std::numeric_limits<size_t>::max(), 0, 0, 0,
        floating));
    EXPECT_EQ(bytes, original);
  }
}

}  // namespace
}  // namespace blink
