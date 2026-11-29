// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#ifndef CHROME_COMMON_CM_PROFILE_CRYPTO_SQL_H_
#define CHROME_COMMON_CM_PROFILE_CRYPTO_SQL_H_
#include <string>
#include <vector>

#include "base/files/file_path.h"
#include "chrome/common/cm_profile_crypto_value.h"
namespace cm_browser::profile_crypto {
bool RewriteDatabase(const base::FilePath& path,
                     const os_crypt_async::Encryptor& source,
                     const os_crypt_async::Encryptor& target, Result& result);
bool LegacyDatabase(const base::FilePath& path);
bool EmptyDeviceSessions(const base::FilePath& path);
std::vector<std::string> DeviceSessionSites(const base::FilePath& path);
}  // namespace cm_browser::profile_crypto
#endif
