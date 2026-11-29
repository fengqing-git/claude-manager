// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#ifndef CHROME_COMMON_CM_PROFILE_CRYPTO_FILES_H_
#define CHROME_COMMON_CM_PROFILE_CRYPTO_FILES_H_
#include <string>
#include "base/files/file_path.h"
#include "chrome/common/cm_profile_crypto_value.h"
namespace cm_browser::profile_crypto {
bool LegacyProfile(const base::FilePath& root);
bool RewriteFiles(const base::FilePath& root, const std::string& old_device,
                  const std::string& new_device,
                  const os_crypt_async::Encryptor& source,
                  const os_crypt_async::Encryptor& target, Result& result);
bool RebindPreferences(const base::FilePath& root, const std::string& old_device,
                       const std::string& new_device,
                       const os_crypt_async::Encryptor& encryptor, Result& result);
}  // namespace cm_browser::profile_crypto
#endif
