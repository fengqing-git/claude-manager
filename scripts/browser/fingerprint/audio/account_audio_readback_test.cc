// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "third_party/blink/renderer/platform/audio/account_audio_readback.h"

#include <array>
#include <bit>
#include <cmath>
#include <limits>
#include <vector>

#include "testing/gtest/include/gtest/gtest.h"

namespace blink {
namespace {

std::array<uint8_t, 32> AudioSeed(uint8_t value) {
  std::array<uint8_t, 32> seed;
  seed.fill(value);
  return seed;
}

std::vector<float> Observe(const AccountFingerprint* account, uint32_t domain) {
  AccountAudioReadback readback(account, domain);
  std::vector<float> values;
  for (uint32_t index = 0; index < 128; ++index) {
    values.push_back(readback.Apply(0.125f, index));
  }
  return values;
}

TEST(AccountAudioReadbackTest, AnalysisIsStableDistinctAndDomainSeparated) {
  AccountFingerprint first(AudioSeed(1)), second(AudioSeed(2));
  const auto time = Observe(&first, kAccountAnalyserTimeDomain);
  EXPECT_EQ(time, Observe(&first, kAccountAnalyserTimeDomain));
  EXPECT_NE(time, Observe(&second, kAccountAnalyserTimeDomain));
  EXPECT_NE(time, Observe(&first, kAccountAnalyserFrequencyDomain));
  AccountAudioReadback again(&first, kAccountAnalyserTimeDomain);
  for (uint32_t index = 0; index < time.size(); ++index) {
    EXPECT_EQ(time[index], again.Apply(time[index], index));
    EXPECT_LE(std::abs(time[index] - 0.125f), 0.000001f);
  }
}

TEST(AccountAudioReadbackTest, PrefixAndRestartedReadersUseIdenticalSamples) {
  AccountFingerprint account(AudioSeed(3));
  const auto full = Observe(&account, kAccountAnalyserTimeDomain);
  AccountAudioReadback short_read(&account, kAccountAnalyserTimeDomain);
  for (uint32_t index = 0; index < 17; ++index) {
    EXPECT_EQ(full[index], short_read.Apply(0.125f, index));
  }
  AccountAudioReadback byte_read(&account, kAccountAnalyserTimeDomain);
  for (uint32_t index = 0; index < full.size(); ++index) {
    const float source = byte_read.Apply(0.125f, index);
    const auto from_float = static_cast<uint8_t>(128 * (full[index] + 1));
    const auto from_byte = static_cast<uint8_t>(128 * (source + 1));
    EXPECT_EQ(from_float, from_byte);
  }
}

TEST(AccountAudioReadbackTest,
     SilenceSpecialValuesAndUnmanagedReadersAreUnchanged) {
  AccountFingerprint account(AudioSeed(4));
  AccountAudioReadback managed(&account, kAccountAnalyserTimeDomain);
  AccountAudioReadback unmanaged(nullptr, kAccountAnalyserTimeDomain);
  const std::array<float, 6> values = {0.0f,
                                       -0.0f,
                                       std::numeric_limits<float>::denorm_min(),
                                       std::numeric_limits<float>::infinity(),
                                       -std::numeric_limits<float>::infinity(),
                                       std::numeric_limits<float>::quiet_NaN()};
  for (uint32_t index = 0; index < values.size(); ++index) {
    EXPECT_EQ(std::bit_cast<uint32_t>(managed.Apply(values[index], index)),
              std::bit_cast<uint32_t>(values[index]));
    EXPECT_EQ(std::bit_cast<uint32_t>(unmanaged.Apply(values[index], index)),
              std::bit_cast<uint32_t>(values[index]));
  }
  EXPECT_EQ(unmanaged.Apply(0.125f, 0), 0.125f);
}

TEST(AccountAudioReadbackTest, VersionTwoKeepsBothAnalyserDomainsBitExact) {
  const AccountFingerprint account(AudioSeed(5), 2);
  const std::array<uint32_t, 9> values = {0x3e000000, 0xbeaaaaab, 0x3f800001,
                                          0,          0x80000000, 0x00000001,
                                          0x7f800000, 0xff800000, 0x7fc00055};
  for (uint32_t domain :
       {kAccountAnalyserTimeDomain, kAccountAnalyserFrequencyDomain}) {
    AccountAudioReadback readback(&account, domain);
    for (uint32_t index = 0; index < 128; ++index) {
      const uint32_t bits = values[index % values.size()];
      EXPECT_EQ(std::bit_cast<uint32_t>(
                    readback.Apply(std::bit_cast<float>(bits), index)),
                bits);
    }
  }
}

}  // namespace
}  // namespace blink
