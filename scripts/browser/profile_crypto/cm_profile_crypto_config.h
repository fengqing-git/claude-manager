// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#ifndef CHROME_COMMON_CM_PROFILE_CRYPTO_CONFIG_H_
#define CHROME_COMMON_CM_PROFILE_CRYPTO_CONFIG_H_

#include <array>
#include <cstdint>
#include <optional>
#include <string>
#include <string_view>

namespace cm_browser {
struct Configuration;

class ProfileKey {
 public:
  ProfileKey();
  ~ProfileKey();
  ProfileKey(ProfileKey&& other) noexcept;
  ProfileKey& operator=(ProfileKey&& other) noexcept;
  ProfileKey(const ProfileKey&) = delete;
  ProfileKey& operator=(const ProfileKey&) = delete;
  std::array<uint8_t, 32> bytes{};
};

struct ProfileEncryption {
  int version = -1;
  ProfileKey key;
};

struct ProfileRekey {
  std::string account;
  std::string nonce;
  ProfileKey key;
};

std::optional<Configuration> ParseEncryptedConfiguration(
    std::string_view json,
    std::optional<Configuration> (*parse_plain)(std::string_view));
}  // namespace cm_browser
#endif
