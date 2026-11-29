// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#ifndef CHROME_COMMON_CM_PROFILE_CRYPTO_VALUE_H_
#define CHROME_COMMON_CM_PROFILE_CRYPTO_VALUE_H_

#include <map>
#include <optional>
#include <set>
#include <string>
#include <string_view>

#include "components/os_crypt/async/common/encryptor.h"

namespace cm_browser::profile_crypto {
struct Result {
  bool ok = false;
  std::string error;
  std::map<std::string, uint64_t> stores;
  uint64_t values = 0;
  // Sign-ins bound to this device cannot move: a copy leaves them out and names them.
  std::set<std::string> left_out;
  std::set<std::string> left_out_sites;
  bool Fail(std::string_view code);
  void Count(std::string_view store);
  void LeaveOut(std::string_view kind, std::string_view site = {});
};

inline constexpr size_t kMaxLeftOutSites = 64;

bool Ciphertext(std::string_view value);
std::optional<std::string> Reencrypt(
    std::string_view value, const os_crypt_async::Encryptor& source,
    const os_crypt_async::Encryptor& target);
}  // namespace cm_browser::profile_crypto
#endif
