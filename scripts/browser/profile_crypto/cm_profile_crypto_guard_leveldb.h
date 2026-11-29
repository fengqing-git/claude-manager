// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#ifndef CHROME_COMMON_CM_PROFILE_CRYPTO_GUARD_LEVELDB_H_
#define CHROME_COMMON_CM_PROFILE_CRYPTO_GUARD_LEVELDB_H_
#include "base/files/file_path.h"
namespace cm_browser::profile_crypto {
bool LegacyLevelDatabase(const base::FilePath& directory);
}  // namespace cm_browser::profile_crypto
#endif
