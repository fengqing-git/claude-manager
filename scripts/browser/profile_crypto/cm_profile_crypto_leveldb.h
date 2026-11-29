// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#ifndef CHROME_COMMON_CM_PROFILE_CRYPTO_LEVELDB_H_
#define CHROME_COMMON_CM_PROFILE_CRYPTO_LEVELDB_H_
#include "base/files/file_path.h"
#include "chrome/common/cm_profile_crypto_value.h"
namespace cm_browser::profile_crypto {
bool RewriteSyncDatabase(const base::FilePath& directory,
                         const os_crypt_async::Encryptor* source,
                         const os_crypt_async::Encryptor* target, Result& result);
}  // namespace cm_browser::profile_crypto
#endif
