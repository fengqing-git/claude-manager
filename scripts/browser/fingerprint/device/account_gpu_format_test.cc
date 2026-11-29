// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "third_party/blink/renderer/platform/graphics/account_gpu_readback.h"

#include <algorithm>
#include <array>
#include <utility>
#include <vector>

#include "testing/gtest/include/gtest/gtest.h"

namespace blink {
namespace {

AccountFingerprint Profile(uint8_t value) {
  std::array<uint8_t, 32> seed;
  seed.fill(value);
  return AccountFingerprint(seed);
}

TEST(AccountGpuFormatTest, IntegerDepthAlphaAndCoarsePackedResultsRemainExact) {
  for (uint32_t format :
       {0x8d94u, 0x8228u, 0x8d98u, 0x8d99u, 0x1902u, 0x1906u}) {
    for (uint32_t type : {0x1401u, 0x1403u, 0x1405u, 0x1406u}) {
      EXPECT_FALSE(AccountGpuReadbackColorFormat(format, type));
    }
  }
  for (uint32_t type : {0x8363u, 0x8033u, 0x8034u, 0x8c3bu}) {
    EXPECT_FALSE(AccountGpuReadbackColorFormat(0x1907, type));
    EXPECT_FALSE(AccountGpuReadbackColorFormat(0x1908, type));
  }
}

TEST(AccountGpuFormatTest, ExistingRgba8AndFloatMasksAreUnchanged) {
  const auto account = Profile(5);
  for (bool floating : {false, true}) {
    std::vector<uint8_t> before(floating ? 128 : 32, 0x3f);
    auto expected = before;
    auto actual = before;
    ASSERT_TRUE(ApplyAccountPackedGpuReadback(
        account, expected, 4, 2, floating ? 64 : 16, 0, 0, 0, floating));
    ASSERT_TRUE(ApplyAccountGpuReadbackFormat(
        account, actual, 4, 2, floating ? 64 : 16, 0, 0, 0, 0x1908,
        floating ? 0x1406 : 0x1401));
    EXPECT_EQ(actual, expected);
  }
}

TEST(AccountGpuFormatTest, PackedColorsAreStableDistinctAndKeepTheirAlpha) {
  const auto first = Profile(3);
  const auto second = Profile(4);
  for (const auto [type, alpha_mask] :
       {std::pair{0x8368u, 0xc0000000u}, {0x8c3eu, 0xf8000000u}}) {
    const uint32_t format = type == 0x8c3e ? 0x1907 : 0x1908;
    const auto layout = AccountGpuReadbackColorFormat(format, type);
    std::vector<uint8_t> input(layout.pixel_bytes * 32, 0x5a);
    auto a = input, repeat = input, b = input;
    ASSERT_TRUE(ApplyAccountGpuReadbackFormat(
        first, a, 16, 2, layout.pixel_bytes * 16, 0, 0, 0, format, type));
    ASSERT_TRUE(ApplyAccountGpuReadbackFormat(
        first, repeat, 16, 2, layout.pixel_bytes * 16, 0, 0, 0, format, type));
    ASSERT_TRUE(ApplyAccountGpuReadbackFormat(
        second, b, 16, 2, layout.pixel_bytes * 16, 0, 0, 0, format, type));
    EXPECT_EQ(a, repeat);
    EXPECT_NE(a, b);
    ASSERT_TRUE(ApplyAccountGpuReadbackFormat(
        first, repeat, 16, 2, layout.pixel_bytes * 16, 0, 0, 0, format, type));
    EXPECT_EQ(a, repeat);
    for (size_t index = 0; index < a.size(); index += layout.pixel_bytes) {
      const auto actual =
          AccountGpuReadComponent<uint32_t>(std::span(a).subspan(index));
      EXPECT_EQ(actual & alpha_mask, uint32_t{0x5a5a5a5a} & alpha_mask);
    }
  }
}

TEST(AccountGpuFormatTest, NormalizedSubchannelsKeepAlphaSignAndHighBits) {
  const auto account = Profile(10);
  for (uint32_t format :
       {0x1903u, 0x8227u, 0x1907u, 0x1908u, 0x1909u, 0x190au}) {
    for (uint32_t type :
         {0x1401u, 0x1400u, 0x1403u, 0x1402u, 0x1405u, 0x1404u}) {
      const auto layout = AccountGpuReadbackColorFormat(format, type);
      ASSERT_TRUE(layout);
      std::vector<uint8_t> input(layout.pixel_bytes * 8, 0x5a), output = input;
      ASSERT_TRUE(ApplyAccountGpuReadbackFormat(
          account, output, 8, 1, output.size(), 0, 0, 0, format, type));
      for (size_t offset = 0; offset < output.size();
           offset += layout.component_bytes) {
        const unsigned channel =
            (offset / layout.component_bytes) % layout.channels;
        const auto before = std::span(input).subspan(offset);
        const auto after = std::span(output).subspan(offset);
        const auto difference =
            layout.component_bytes == 1
                ? static_cast<uint32_t>(after[0] ^ before[0])
            : layout.component_bytes == 2
                ? static_cast<uint32_t>(
                      AccountGpuReadComponent<uint16_t>(after) ^
                      AccountGpuReadComponent<uint16_t>(before))
                : AccountGpuReadComponent<uint32_t>(after) ^
                      AccountGpuReadComponent<uint32_t>(before);
        EXPECT_EQ(difference & ~uint32_t{1}, 0u);
        if (channel >= layout.color_channels)
          EXPECT_EQ(difference, 0u);
      }
    }
  }
}

TEST(AccountGpuFormatTest, PackedSharedExponentDoesNotCreateZeroChannels) {
  const auto account = Profile(11);
  const uint32_t source = 0x88020000;
  auto bytes = std::bit_cast<std::array<uint8_t, sizeof(source)>>(source);
  ASSERT_TRUE(ApplyAccountGpuReadbackFormat(account, bytes, 1, 1, 4, 0, 0, 0,
                                            0x1907, 0x8c3e));
  const auto actual = std::bit_cast<uint32_t>(bytes);
  EXPECT_EQ(actual & 0x1ff, 0u);
  EXPECT_EQ(actual & 0xf8000000, source & 0xf8000000);
}

TEST(AccountGpuFormatTest, HalfFloatKeepsAlphaSilenceAndExceptionalBits) {
  const auto account = Profile(8);
  const std::array<uint16_t, 8> samples = {0x3400, 0x3800, 0x3a00, 0x3800,
                                           0,      0x7c00, 0x7e01, 0x3c00};
  auto bytes = std::bit_cast<std::array<uint8_t, sizeof(samples)>>(samples);
  ASSERT_TRUE(ApplyAccountGpuReadbackFormat(account, bytes, 2, 1, 16, 0, 0, 0,
                                            0x1908, 0x140b));
  const auto actual = std::bit_cast<std::array<uint16_t, 8>>(bytes);
  EXPECT_EQ(actual[3], samples[3]);
  for (size_t index = 4; index < samples.size(); ++index)
    EXPECT_EQ(actual[index], samples[index]);
  for (size_t index = 0; index < 3; ++index)
    EXPECT_EQ(actual[index] & ~3u, samples[index] & ~3u);
  const auto once = bytes;
  ASSERT_TRUE(ApplyAccountGpuReadbackFormat(account, bytes, 2, 1, 16, 0, 0, 0,
                                            0x1908, 0x140b));
  EXPECT_EQ(bytes, once);
}

TEST(AccountGpuFormatTest, NewFormatsPreservePaddingAndCoordinateCrop) {
  const auto account = Profile(9);
  const auto layout = AccountGpuReadbackColorFormat(0x1908, 0x140b);
  std::vector<uint8_t> full(8 * 8 * 2, 0x38), crop(80, 0xa5);
  std::fill_n(crop.begin() + 8, 24, 0x38);
  std::fill_n(crop.begin() + 48, 24, 0x38);
  ASSERT_TRUE(ApplyAccountGpuReadbackFormat(account, full, 8, 2, 64, 0, 0, 0,
                                            0x1908, 0x140b));
  ASSERT_TRUE(ApplyAccountGpuReadbackFormat(account, crop, 3, 2, 40, 8, 2, 0,
                                            0x1908, 0x140b));
  for (size_t index = 0; index < crop.size(); ++index) {
    if (index >= 8 && index < 32)
      EXPECT_EQ(crop[index], full[index + 8]);
    else if (index >= 48 && index < 72)
      EXPECT_EQ(crop[index], full[index + 32]);
    else
      EXPECT_EQ(crop[index], 0xa5);
  }
  const auto before = crop;
  EXPECT_FALSE(ApplyAccountGpuReadbackFormat(account, crop, 3, 2, 23, 8, 0, 0,
                                             0x1908, 0x140b));
  EXPECT_EQ(crop, before);
  EXPECT_EQ(layout.pixel_bytes, 8u);
}

TEST(AccountGpuFormatTest, VersionTwoKeepsAllSupportedReadbackFormatsExact) {
  std::array<uint8_t, 32> seed;
  seed.fill(13);
  const AccountFingerprint account(seed, 2);
  for (uint32_t format :
       {0x1903u, 0x8227u, 0x1907u, 0x1908u, 0x1909u, 0x190au}) {
    for (uint32_t type : {0x1401u, 0x1400u, 0x1403u, 0x1402u, 0x1405u, 0x1404u,
                          0x140bu, 0x8d61u, 0x1406u, 0x8368u, 0x8c3eu}) {
      const auto layout = AccountGpuReadbackColorFormat(format, type);
      if (!layout)
        continue;
      const size_t row_bytes = 3 * layout.pixel_bytes + 7;
      std::vector<uint8_t> bytes(11 + 2 * row_bytes + 13);
      for (size_t index = 0; index < bytes.size(); ++index) {
        bytes[index] = static_cast<uint8_t>(index * 37);
      }
      const auto original = bytes;
      ASSERT_TRUE(ApplyAccountGpuReadbackFormat(account, bytes, 3, 2, row_bytes,
                                                11, 5, 3, format, type));
      ASSERT_TRUE(ApplyAccountGpuReadbackFormat(account, bytes, 3, 2, row_bytes,
                                                11, 5, 3, format, type));
      EXPECT_EQ(bytes, original) << format << ',' << type;
      EXPECT_FALSE(ApplyAccountGpuReadbackFormat(account, bytes, 3, 2,
                                                 3 * layout.pixel_bytes - 1, 11,
                                                 0, 0, format, type));
      EXPECT_FALSE(ApplyAccountGpuReadbackFormat(
          account, bytes, 3, 2, row_bytes, bytes.size(), 0, 0, format, type));
      EXPECT_EQ(bytes, original);
    }
  }
}

}  // namespace
}  // namespace blink
