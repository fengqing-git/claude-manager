// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "third_party/blink/renderer/modules/mediastream/account_media_policy.h"

#include <array>

#include "testing/gtest/include/gtest/gtest.h"
#include "third_party/blink/renderer/platform/account_fingerprint.h"

namespace blink {
namespace {

std::array<uint8_t, 32> Seed(uint8_t value) {
  std::array<uint8_t, 32> seed = {};
  seed.fill(value);
  return seed;
}

TEST(AccountMediaPolicyTest, MissingPermissionDoesNotExposeALabel) {
  const AccountFingerprint account(Seed(1));
  EXPECT_TRUE(AccountMediaDeviceLabel(
      account, "", mojom::blink::MediaDeviceType::kMediaVideoInput, "").empty());
  EXPECT_TRUE(AccountMediaDeviceLabel(
      account, "opaque", mojom::blink::MediaDeviceType::kMediaVideoInput, "")
                  .empty());
  EXPECT_TRUE(AccountMediaDeviceLabel(
      account, "", mojom::blink::MediaDeviceType::kMediaVideoInput,
      "Private Model Without An Identifier").empty());
}

TEST(AccountMediaPolicyTest, RealBrandIsNotPresentInTheVisibleLabel) {
  const AccountFingerprint account(Seed(1));
  const String alias = AccountMediaDeviceLabel(
      account, "opaque-camera", mojom::blink::MediaDeviceType::kMediaVideoInput,
      "Private Camera Model");
  EXPECT_TRUE(alias.starts_with("Camera "));
  EXPECT_FALSE(alias.contains("Private"));
  EXPECT_FALSE(alias.contains("Model"));
  EXPECT_FALSE(alias.contains("opaque"));
}

TEST(AccountMediaPolicyTest, SameDeviceRetainsItsAliasAcrossCalls) {
  const AccountFingerprint account(Seed(1));
  EXPECT_EQ(AccountMediaDeviceLabel(
                account, "opaque-mic",
                mojom::blink::MediaDeviceType::kMediaAudioInput, "Brand One"),
            AccountMediaDeviceLabel(
                account, "opaque-mic",
                mojom::blink::MediaDeviceType::kMediaAudioInput,
                "Brand Two After Driver Rename"));
}

TEST(AccountMediaPolicyTest, DifferentDevicesAccountsAndKindsHaveDifferentLabels) {
  const AccountFingerprint account(Seed(1));
  const AccountFingerprint other(Seed(2));
  const String first = AccountMediaDeviceLabel(
      account, "opaque-a", mojom::blink::MediaDeviceType::kMediaAudioInput,
      "Private Microphone");
  EXPECT_NE(first, AccountMediaDeviceLabel(
                       account, "opaque-b",
                       mojom::blink::MediaDeviceType::kMediaAudioInput,
                       "Private Microphone"));
  EXPECT_NE(first, AccountMediaDeviceLabel(
                       other, "opaque-a",
                       mojom::blink::MediaDeviceType::kMediaAudioInput,
                       "Private Microphone"));
  EXPECT_NE(first, AccountMediaDeviceLabel(
                       account, "opaque-a",
                       mojom::blink::MediaDeviceType::kMediaAudioOutput,
                       "Private Microphone"));
}

}  // namespace
}  // namespace blink
