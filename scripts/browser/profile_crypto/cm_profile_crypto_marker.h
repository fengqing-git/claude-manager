// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#ifndef CHROME_COMMON_CM_PROFILE_CRYPTO_MARKER_H_
#define CHROME_COMMON_CM_PROFILE_CRYPTO_MARKER_H_
#include <optional>
#include <string>
#include <string_view>
#include "base/files/file_path.h"
#include "chrome/common/cm_profile_crypto_value.h"
namespace cm_browser::profile_crypto {
struct Marker {
  std::string account;
  std::string nonce;
  std::string device;
};
std::optional<Marker> ReadMarker(const base::FilePath& root,
                                const os_crypt_async::Encryptor& encryptor,
                                std::string_view expected_account);
bool WriteMarker(const base::FilePath& root, const Marker& marker,
                 const os_crypt_async::Encryptor& encryptor);
bool HasMarker(const base::FilePath& root);
bool EmptyProfile(const base::FilePath& root);
}  // namespace cm_browser::profile_crypto
#endif
