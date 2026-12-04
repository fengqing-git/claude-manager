// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "third_party/blink/renderer/platform/account_fingerprint.h"

#include <algorithm>
#include <array>
#include <atomic>
#include <bit>
#include <cmath>
#include <cstdlib>
#include <limits>
#include <memory>
#include <vector>

#include "base/memory/raw_ptr.h"
#include "base/threading/simple_thread.h"
#include "testing/gtest/include/gtest/gtest.h"
#include "third_party/blink/public/common/device_memory/approximated_device_memory.h"
#include "third_party/blink/public/common/fingerprinting/account_profile_seed.h"
#include "third_party/blink/public/platform/web_account_fingerprint.h"

namespace blink {
namespace {

std::array<uint8_t, 32> Seed(uint8_t value) {
  std::array<uint8_t, 32> seed = {};
  seed.fill(value);
  return seed;
}

std::vector<uint8_t> Pixels(size_t count) {
  std::vector<uint8_t> pixels(count * 4);
  for (size_t index = 0; index < count; ++index) {
    pixels[index * 4] = 120;
    pixels[index * 4 + 1] = 134;
    pixels[index * 4 + 2] = 200;
    pixels[index * 4 + 3] = 255;
  }
  return pixels;
}

TEST(AccountFingerprintTest, PixelOutputsAreStableDistinctAndIdempotent) {
  AccountFingerprint first(Seed(1));
  AccountFingerprint second(Seed(2));
  auto a = Pixels(64);
  auto repeated = a;
  auto b = a;
  ASSERT_TRUE(first.PerturbOpaqueRgba8(a, 16, 4, 64, false));
  ASSERT_TRUE(first.PerturbOpaqueRgba8(repeated, 16, 4, 64, false));
  ASSERT_TRUE(second.PerturbOpaqueRgba8(b, 16, 4, 64, false));
  EXPECT_EQ(a, repeated);
  EXPECT_NE(a, b);
  ASSERT_TRUE(first.PerturbOpaqueRgba8(a, 16, 4, 64, false));
  EXPECT_EQ(a, repeated);
}

TEST(AccountFingerprintTest,
     AlgorithmVersionIsExplicitAndProfileWordsAreStable) {
  const AccountFingerprint legacy(Seed(1));
  const AccountFingerprint explicit_legacy(Seed(1), 1);
  const AccountFingerprint native(Seed(1), 2);
  EXPECT_EQ(legacy.algorithm_version(), 1u);
  EXPECT_EQ(explicit_legacy.algorithm_version(), 1u);
  EXPECT_EQ(native.algorithm_version(), 2u);
  EXPECT_FALSE(legacy.UsesNativeReadbacks());
  EXPECT_TRUE(native.UsesNativeReadbacks());
  for (uint32_t domain : {0x43505531u, 0x47505531u, 0x464f4e31u}) {
    for (uint32_t index = 0; index < 32; ++index) {
      EXPECT_EQ(native.ProfileWord(domain, index),
                legacy.ProfileWord(domain, index));
    }
  }
}

TEST(AccountFingerprintDeathTest, UnsupportedAlgorithmsCannotBeConfigured) {
  EXPECT_DEATH_IF_SUPPORTED(AccountFingerprint(Seed(1), 0), "");
  EXPECT_DEATH_IF_SUPPORTED(AccountFingerprint(Seed(1), 3), "");
}

TEST(AccountFingerprintTest, ProfileDerivationIsStableAndDomainSeparated) {
  AccountFingerprint first(Seed(1));
  AccountFingerprint second(Seed(2));
  EXPECT_EQ(first.ProfileWord(0x43505531, 0), 0x58e363f9u);
  EXPECT_EQ(first.ProfileWord(0x47505531, 0), 0x3d5e453bu);
  EXPECT_EQ(first.ProfileWord(0x43505531, 1), 0xa6d455bfu);
  EXPECT_EQ(second.ProfileWord(0x43505531, 0), 0xacc24c37u);
  EXPECT_EQ(first.ProfileWord(0x43505531, 0),
            AccountProfileWord(Seed(1), 0x43505531, 0));
}

TEST(AccountFingerprintTest, MemoryProfilesStayWithinTheNativeDeviceClass) {
  for (uint32_t word = 0; word < 12; ++word) {
    EXPECT_EQ(AccountProfileMemory(word, 4), 4);
    EXPECT_EQ(AccountProfileMemory(word, 8), 8);
    const float medium = AccountProfileMemory(word, 16);
    EXPECT_TRUE(medium == 8 || medium == 16);
    const float large = AccountProfileMemory(word, 32);
    EXPECT_TRUE(large == 8 || large == 16 || large == 32);
  }
}

TEST(AccountFingerprintTest, VersionOnePixelVectorDoesNotDrift) {
  AccountFingerprint fingerprint(Seed(1));
  auto pixels = Pixels(8);
  ASSERT_TRUE(fingerprint.PerturbOpaqueRgba8(pixels, 8, 1, 32, false));
  const std::vector<uint8_t> expected = {
      121, 134, 201, 255, 120, 134, 200, 255, 121, 135, 201,
      255, 121, 134, 200, 255, 121, 135, 201, 255, 120, 134,
      200, 255, 120, 135, 201, 255, 121, 134, 200, 255};
  EXPECT_EQ(pixels, expected);
}

TEST(AccountFingerprintTest, PixelOrderAndCroppedReadbacksAgree) {
  AccountFingerprint fingerprint(Seed(3));
  auto full = Pixels(64);
  auto bgra = full;
  for (size_t offset = 0; offset < bgra.size(); offset += 4) {
    std::swap(bgra[offset], bgra[offset + 2]);
  }
  auto cropped = Pixels(8);
  ASSERT_TRUE(fingerprint.PerturbOpaqueRgba8(full, 16, 4, 64, false));
  ASSERT_TRUE(fingerprint.PerturbOpaqueRgba8(bgra, 16, 4, 64, true));
  ASSERT_TRUE(fingerprint.PerturbOpaqueRgba8(cropped, 8, 1, 32, false, 5, 2));
  for (size_t offset = 0; offset < bgra.size(); offset += 4) {
    std::swap(bgra[offset], bgra[offset + 2]);
  }
  EXPECT_EQ(full, bgra);
  EXPECT_TRUE(std::equal(cropped.begin(), cropped.end(),
                         full.begin() + 2 * 64 + 5 * 4));
}

TEST(AccountFingerprintTest, PaddingAndNonOpaquePixelsArePreserved) {
  AccountFingerprint fingerprint(Seed(4));
  auto pixels = Pixels(4);
  pixels.resize(24, 47);
  pixels[3] = 0;
  pixels[7] = 128;
  const auto original = pixels;
  ASSERT_TRUE(fingerprint.PerturbOpaqueRgba8(pixels, 2, 2, 16, false));
  EXPECT_TRUE(std::equal(pixels.begin(), pixels.begin() + 8, original.begin()));
  EXPECT_TRUE(std::equal(pixels.begin() + 8, pixels.begin() + 16,
                         original.begin() + 8));
}

TEST(AccountFingerprintTest, InvalidPixelLayoutsAreRejectedWithoutChanges) {
  AccountFingerprint fingerprint(Seed(5));
  auto pixels = Pixels(4);
  const auto original = pixels;
  EXPECT_FALSE(fingerprint.PerturbOpaqueRgba8(pixels, 3, 2, 8, false));
  EXPECT_FALSE(fingerprint.PerturbOpaqueRgba8(pixels, 2, 3, 8, false));
  EXPECT_FALSE(fingerprint.PerturbOpaqueRgba8(pixels, 0, 2, 8, false));
  EXPECT_EQ(pixels, original);
}

TEST(AccountFingerprintTest, AudioIsStableDistinctAndIdempotent) {
  AccountFingerprint first(Seed(6));
  AccountFingerprint second(Seed(7));
  std::vector<float> a(128, 0.125f);
  auto repeated = a;
  auto b = a;
  ASSERT_TRUE(first.PerturbAudio(a, 0));
  ASSERT_TRUE(first.PerturbAudio(repeated, 0));
  ASSERT_TRUE(second.PerturbAudio(b, 0));
  EXPECT_EQ(a, repeated);
  EXPECT_NE(a, b);
  ASSERT_TRUE(first.PerturbAudio(a, 0));
  EXPECT_EQ(a, repeated);
  for (float sample : a) {
    EXPECT_LE(std::abs(sample - 0.125f), 0.000001f);
  }
}

TEST(AccountFingerprintTest, VersionOneAudioVectorDoesNotDrift) {
  const AccountFingerprint fingerprint(Seed(1));
  std::array<float, 8> samples;
  samples.fill(0.125f);
  ASSERT_TRUE(fingerprint.PerturbAudio(samples, 0));
  const std::array<uint32_t, 8> expected = {0x3e000002, 0x3e000001, 0x3e000002,
                                            0x3e000001, 0x3e000002, 0x3e000003,
                                            0x3e000002, 0x3e000000};
  EXPECT_EQ((std::bit_cast<std::array<uint32_t, 8>>(samples)), expected);
}

TEST(AccountFingerprintTest, AudioChunksMatchTheWholeRendering) {
  const AccountFingerprint fingerprint(Seed(3));
  std::vector<float> whole(1000, 0.125f);
  ASSERT_TRUE(fingerprint.PerturbAudio(whole, 1));
  for (size_t chunk : {size_t{1}, size_t{31}, size_t{32}, size_t{33},
                       size_t{128}, size_t{999}}) {
    std::vector<float> pieces(whole.size(), 0.125f);
    for (size_t frame = 0; frame < pieces.size(); frame += chunk) {
      const size_t count = std::min(chunk, pieces.size() - frame);
      ASSERT_TRUE(fingerprint.PerturbAudio(
          base::span(pieces).subspan(frame, count), 1, frame));
    }
    EXPECT_EQ(pieces, whole);
  }
  std::array<float, 64> last;
  last.fill(0.125f);
  EXPECT_TRUE(fingerprint.PerturbAudio(
      last, 1, std::numeric_limits<uint64_t>::max() - 16));
}

TEST(AccountFingerprintTest, SilenceAndSpecialAudioSamplesAreUnchanged) {
  AccountFingerprint fingerprint(Seed(8));
  std::array<float, 5> samples = {0.0f, -0.0f,
                                  std::numeric_limits<float>::denorm_min(),
                                  std::numeric_limits<float>::infinity(),
                                  std::numeric_limits<float>::quiet_NaN()};
  const auto original = samples;
  ASSERT_TRUE(fingerprint.PerturbAudio(samples, 1));
  for (size_t index = 0; index < samples.size(); ++index) {
    EXPECT_EQ(std::bit_cast<uint32_t>(samples[index]),
              std::bit_cast<uint32_t>(original[index]));
  }
}

TEST(AccountFingerprintTest, VersionTwoKeepsPixelAndAudioBitsWithoutNoise) {
  AccountFingerprint fingerprint(Seed(1), 2);
  auto pixels = Pixels(4);
  pixels.resize(24, 0xa5);
  const auto original_pixels = pixels;
  ASSERT_TRUE(fingerprint.PerturbOpaqueRgba8(pixels, 2, 2, 16, false));
  ASSERT_TRUE(fingerprint.PerturbOpaqueRgba8(pixels, 2, 2, 16, true, 7, 11));
  EXPECT_EQ(pixels, original_pixels);
  EXPECT_FALSE(fingerprint.PerturbOpaqueRgba8(pixels, 3, 2, 8, false));
  EXPECT_FALSE(fingerprint.PerturbOpaqueRgba8(pixels, 2, 3, 16, false));
  EXPECT_FALSE(fingerprint.PerturbOpaqueRgba8(pixels, 0, 2, 16, false));
  EXPECT_EQ(pixels, original_pixels);

  const std::array<uint32_t, 8> bits = {0x3e000000, 0xbeaaaaab, 0x3f800001,
                                        0,          0x80000000, 0x00000001,
                                        0x7f800000, 0x7fc00055};
  auto samples = std::bit_cast<std::array<float, 8>>(bits);
  ASSERT_TRUE(fingerprint.PerturbAudio(samples, 0));
  ASSERT_TRUE(fingerprint.PerturbAudio(samples, 7));
  EXPECT_EQ((std::bit_cast<std::array<uint32_t, 8>>(samples)), bits);
}

// Configuration is process-wide, so each startup case runs in a fresh child
// process. *DeathTest suites run before the others, so no parent test has
// configured the process when these fork.
constexpr uint32_t kMemoryDomain = 0x4d454d31;

class ConcurrentReader : public base::DelegateSimpleThread::Delegate {
 public:
  ConcurrentReader(const AccountFingerprint* neutral,
                   const std::atomic<bool>* configured)
      : neutral_(neutral), configured_(configured) {}

  void Run() override {
    for (int round = 0; round < 20000; ++round) {
      const bool configured_before = configured_->load();
      const auto* current = CurrentAccountFingerprint();
      if (!current) {
        ++missing_;
      } else if (current == neutral_) {
        ++neutral_reads_;
        if (configured_before) {
          ++stale_;
        }
      } else {
        ++account_reads_;
      }
    }
  }

  int missing() const { return missing_; }
  int neutral_reads() const { return neutral_reads_; }
  int account_reads() const { return account_reads_; }
  int stale() const { return stale_; }

 private:
  const raw_ptr<const AccountFingerprint> neutral_;
  const raw_ptr<const std::atomic<bool>> configured_;
  int missing_ = 0;
  int neutral_reads_ = 0;
  int account_reads_ = 0;
  int stale_ = 0;
};

void ExpectNoProfileWhereNoneIsRequired() {
  EXPECT_EQ(CurrentAccountFingerprint(), nullptr);
  EXPECT_EQ(CurrentAccountFingerprintIfConfigured(), nullptr);
}

void ExpectNeutralProfileUntilConfigured() {
  WebAccountFingerprint::RequireConfiguration();
  const auto* neutral = CurrentAccountFingerprint();
  ASSERT_TRUE(neutral);
  EXPECT_EQ(CurrentAccountFingerprintIfConfigured(), neutral);
  EXPECT_EQ(neutral->algorithm_version(), 1u);
  EXPECT_FALSE(neutral->UsesNativeReadbacks());
  EXPECT_EQ(neutral->ProfileWord(7, 3),
            AccountProfileWord(std::array<uint8_t, 32>{}, 7, 3));
  const float host =
      ApproximatedDeviceMemory::GetHostApproximatedDeviceMemory();
  EXPECT_EQ(ApproximatedDeviceMemory::GetApproximatedDeviceMemory(),
            std::min(host, 8.0f));
  EXPECT_EQ(CurrentAccountFingerprint(), neutral);

  EXPECT_TRUE(WebAccountFingerprint::Configure(Seed(9), 2));
  const auto* account = CurrentAccountFingerprint();
  ASSERT_TRUE(account);
  EXPECT_NE(account, neutral);
  EXPECT_EQ(CurrentAccountFingerprintIfConfigured(), account);
  EXPECT_EQ(account->algorithm_version(), 2u);
  EXPECT_EQ(account->ProfileWord(7, 3), AccountProfileWord(Seed(9), 7, 3));
  // Earlier readers keep a valid neutral object.
  EXPECT_EQ(neutral->ProfileWord(7, 3),
            AccountProfileWord(std::array<uint8_t, 32>{}, 7, 3));
  EXPECT_EQ(ApproximatedDeviceMemory::GetApproximatedDeviceMemory(),
            AccountProfileMemory(AccountProfileWord(Seed(9), kMemoryDomain, 0),
                                 host));
}

void ExpectSameConfigurationIsIdempotent() {
  WebAccountFingerprint::RequireConfiguration();
  EXPECT_TRUE(WebAccountFingerprint::Configure(Seed(4), 1));
  const auto* account = CurrentAccountFingerprint();
  const float memory = ApproximatedDeviceMemory::GetApproximatedDeviceMemory();
  EXPECT_FALSE(WebAccountFingerprint::Configure(Seed(4), 1));
  EXPECT_EQ(CurrentAccountFingerprint(), account);
  EXPECT_EQ(ApproximatedDeviceMemory::GetApproximatedDeviceMemory(), memory);
}

void ExpectStartupOrderServesOnlyTheAccount() {
  // RenderThreadStarted(): require, then apply the startup reply, before any
  // worker or worklet thread exists.
  WebAccountFingerprint::RequireConfiguration();
  ASSERT_TRUE(WebAccountFingerprint::Configure(Seed(5), 2));
  const auto* account = CurrentAccountFingerprint();
  std::atomic<bool> configured{true};
  std::vector<std::unique_ptr<ConcurrentReader>> readers;
  std::vector<std::unique_ptr<base::DelegateSimpleThread>> threads;
  for (int index = 0; index < 4; ++index) {
    readers.push_back(std::make_unique<ConcurrentReader>(nullptr, &configured));
    threads.push_back(std::make_unique<base::DelegateSimpleThread>(
        readers.back().get(), "account-reader"));
    threads.back()->Start();
  }
  for (auto& thread : threads) {
    thread->Join();
  }
  for (const auto& reader : readers) {
    EXPECT_EQ(reader->missing(), 0);
    EXPECT_EQ(reader->account_reads(), 20000);
  }
  EXPECT_EQ(CurrentAccountFingerprint(), account);
}

void ExpectWorkersNeverSeeHostValuesDuringLateConfiguration() {
  WebAccountFingerprint::RequireConfiguration();
  const auto* neutral = CurrentAccountFingerprint();
  ASSERT_TRUE(neutral);
  std::atomic<bool> configured{false};
  std::vector<std::unique_ptr<ConcurrentReader>> readers;
  std::vector<std::unique_ptr<base::DelegateSimpleThread>> threads;
  for (int index = 0; index < 4; ++index) {
    readers.push_back(std::make_unique<ConcurrentReader>(neutral, &configured));
    threads.push_back(std::make_unique<base::DelegateSimpleThread>(
        readers.back().get(), "account-reader"));
    threads.back()->Start();
  }
  EXPECT_TRUE(WebAccountFingerprint::Configure(Seed(6), 1));
  configured.store(true);
  for (auto& thread : threads) {
    thread->Join();
  }
  for (const auto& reader : readers) {
    EXPECT_EQ(reader->missing(), 0);
    EXPECT_EQ(reader->stale(), 0);
    EXPECT_EQ(reader->neutral_reads() + reader->account_reads(), 20000);
  }
  EXPECT_EQ(CurrentAccountFingerprint()->ProfileWord(1, 2),
            AccountProfileWord(Seed(6), 1, 2));
}

TEST(AccountFingerprintStartupDeathTest, NoProfileWhereNoneIsRequired) {
  EXPECT_EXIT(
      {
        ExpectNoProfileWhereNoneIsRequired();
        std::_Exit(::testing::Test::HasFailure() ? 1 : 0);
      },
      ::testing::ExitedWithCode(0), "");
}

TEST(AccountFingerprintStartupDeathTest, ReadersBeforeConfigurationAreNeutral) {
  EXPECT_EXIT(
      {
        ExpectNeutralProfileUntilConfigured();
        std::_Exit(::testing::Test::HasFailure() ? 1 : 0);
      },
      ::testing::ExitedWithCode(0), "");
}

TEST(AccountFingerprintStartupDeathTest, SameConfigurationTwiceIsANoOp) {
  EXPECT_EXIT(
      {
        ExpectSameConfigurationIsIdempotent();
        std::_Exit(::testing::Test::HasFailure() ? 1 : 0);
      },
      ::testing::ExitedWithCode(0), "");
}

TEST(AccountFingerprintStartupDeathTest, StartupOrderServesOnlyTheAccount) {
  EXPECT_EXIT(
      {
        ExpectStartupOrderServesOnlyTheAccount();
        std::_Exit(::testing::Test::HasFailure() ? 1 : 0);
      },
      ::testing::ExitedWithCode(0), "");
}

TEST(AccountFingerprintStartupDeathTest, WorkerThreadsNeverSeeHostValues) {
  EXPECT_EXIT(
      {
        ExpectWorkersNeverSeeHostValuesDuringLateConfiguration();
        std::_Exit(::testing::Test::HasFailure() ? 1 : 0);
      },
      ::testing::ExitedWithCode(0), "");
}

TEST(AccountFingerprintStartupDeathTest, ADifferentSecondAccountAborts) {
  EXPECT_DEATH_IF_SUPPORTED(
      {
        WebAccountFingerprint::Configure(Seed(1), 1);
        WebAccountFingerprint::Configure(Seed(2), 1);
      },
      "");
  EXPECT_DEATH_IF_SUPPORTED(
      {
        WebAccountFingerprint::Configure(Seed(1), 1);
        WebAccountFingerprint::Configure(Seed(1), 2);
      },
      "");
}

}  // namespace
}  // namespace blink
