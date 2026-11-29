// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "third_party/blink/public/common/fingerprinting/account_media_profile.h"

#include <algorithm>
#include <set>

#include "testing/gtest/include/gtest/gtest.h"

namespace blink {
namespace {

std::array<uint8_t, 32> Seed(uint8_t value) {
  std::array<uint8_t, 32> seed;
  seed.fill(value);
  return seed;
}

TEST(AccountMediaProfileTest,
     DomainSeparatedIdsAreStableAcrossFreshDerivations) {
  const auto first = DeriveAccountMediaProfile(Seed(1));
  EXPECT_EQ(first.device_ids[0],
            "17df84c5ced16d9c290b420315c7f493c2bffa807c38809f411a6e1a60a628e1");
  EXPECT_EQ(first.device_ids[1],
            "a6e819b4d9bb5d36abdc171ea1fc0c2be86f4933ae2c904d534ea207cbb281df");
  EXPECT_EQ(first.device_ids[2],
            "645edf0c9d97e030eaad38d7dc16ec1021e76fdc8870a6eabccbf328b4eea5ac");
  EXPECT_EQ(first.group_id,
            "4391f43cc955714ce6fbfde3d831f581a61d0469255145ecb443865157645991");
  EXPECT_EQ(first, DeriveAccountMediaProfile(Seed(1)));
  EXPECT_NE(first, DeriveAccountMediaProfile(Seed(2)));
  std::set<std::string> identities(first.device_ids.begin(),
                                   first.device_ids.end());
  identities.insert(first.group_id);
  EXPECT_EQ(identities.size(), 4u);
  for (const auto& value : identities) {
    EXPECT_EQ(value.size(), 64u);
    EXPECT_TRUE(std::ranges::all_of(value, [](char byte) {
      return (byte >= '0' && byte <= '9') || (byte >= 'a' && byte <= 'f');
    }));
  }
}

TEST(AccountMediaProfileTest,
     ConfigurationIsIdempotentButCannotReplaceAnIdentity) {
  const auto seed = Seed(42);
  ConfigureAccountMediaProfile(seed);
  ConfigureAccountMediaProfile(seed);
  EXPECT_TRUE(AccountMediaProfileConfigured());
  const auto profile = DeriveAccountMediaProfile(seed);
  for (size_t index = 0; index < profile.device_ids.size(); ++index) {
    EXPECT_EQ(
        AccountMediaRawDeviceId(static_cast<AccountMediaDeviceKind>(index)),
        profile.device_ids[index]);
  }
  EXPECT_EQ(AccountMediaRawGroupId(), profile.group_id);
  EXPECT_DEATH_IF_SUPPORTED(ConfigureAccountMediaProfile(Seed(43)), "");
}

TEST(AccountMediaProfileTest, GenericLabelsAndFixedOutputHaveNoHostIdentity) {
  EXPECT_EQ(AccountMediaDeviceLabel(AccountMediaDeviceKind::kVideoInput),
            "Camera");
  EXPECT_EQ(AccountMediaDeviceLabel(AccountMediaDeviceKind::kAudioInput),
            "Microphone");
  EXPECT_EQ(AccountMediaDeviceLabel(AccountMediaDeviceKind::kAudioOutput),
            "Speakers");
  EXPECT_EQ(kAccountVideoWidth, 640);
  EXPECT_EQ(kAccountVideoHeight, 480);
  EXPECT_EQ(kAccountVideoFrameRate, 30);
  EXPECT_EQ(kAccountAudioSampleRate, 48000);
  EXPECT_EQ(kAccountAudioChannelCount, 1);
  EXPECT_EQ(kAccountAudioFramesPerBuffer, 480);
}

}  // namespace
}  // namespace blink
