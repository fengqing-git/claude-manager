// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "third_party/blink/public/common/fingerprinting/account_media_profile.h"

#include <cstddef>
#include <optional>
#include <utility>

#include "base/check.h"
#include "base/check_op.h"
#include "base/no_destructor.h"
#include "base/strings/string_number_conversions.h"
#include "base/synchronization/lock.h"
#include "crypto/hmac.h"

namespace blink {
namespace {

struct MediaProfileState {
  base::Lock lock;
  std::optional<AccountMediaProfileIds> profile;
};

MediaProfileState& State() {
  static base::NoDestructor<MediaProfileState> state;
  return *state;
}

std::string DeriveId(const std::array<uint8_t, 32>& seed, uint8_t purpose) {
  std::array<uint8_t, 24> message = {'C', 'M', 'M', 'E', 'D', 'I', 'A', 0,
                                     'P', 'R', 'O', 'F', 'I', 'L', 'E', 1};
  message.back() = purpose;
  const auto digest = crypto::hmac::SignSha256(seed, message);
  return base::HexEncodeLower(digest);
}

}  // namespace

AccountMediaProfileIds DeriveAccountMediaProfile(
    const std::array<uint8_t, 32>& seed) {
  AccountMediaProfileIds profile;
  for (size_t index = 0; index < profile.device_ids.size(); ++index) {
    profile.device_ids[index] = DeriveId(seed, static_cast<uint8_t>(index));
  }
  profile.group_id = DeriveId(seed, 3);
  return profile;
}

void ConfigureAccountMediaProfile(const std::array<uint8_t, 32>& seed) {
  auto profile = DeriveAccountMediaProfile(seed);
  auto& state = State();
  base::AutoLock guard(state.lock);
  CHECK(!state.profile || *state.profile == profile);
  state.profile = std::move(profile);
}

bool AccountMediaProfileConfigured() {
  auto& state = State();
  base::AutoLock guard(state.lock);
  return state.profile.has_value();
}

std::string AccountMediaRawDeviceId(AccountMediaDeviceKind kind) {
  const size_t index = static_cast<size_t>(kind);
  auto& state = State();
  base::AutoLock guard(state.lock);
  CHECK(state.profile);
  CHECK_LT(index, state.profile->device_ids.size());
  return state.profile->device_ids[index];
}

std::string AccountMediaRawGroupId() {
  auto& state = State();
  base::AutoLock guard(state.lock);
  CHECK(state.profile);
  return state.profile->group_id;
}

std::string_view AccountMediaDeviceLabel(AccountMediaDeviceKind kind) {
  switch (kind) {
    case AccountMediaDeviceKind::kAudioInput:
      return "Microphone";
    case AccountMediaDeviceKind::kVideoInput:
      return "Camera";
    case AccountMediaDeviceKind::kAudioOutput:
      return "Speakers";
  }
  CHECK(false);
}

}  // namespace blink
