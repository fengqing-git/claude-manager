// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#ifndef CHROME_COMMON_CM_PROFILE_CRYPTO_PATHS_H_
#define CHROME_COMMON_CM_PROFILE_CRYPTO_PATHS_H_
#include "base/files/file_path.h"
namespace cm_browser::profile_crypto {
enum class StorePath {
  kOpaque, kPreferences, kDatabase, kCipherFile, kSessions,
  kLevelDbCurrent, kEnclave, kDeviceSessions,
};
StorePath Classify(const base::FilePath& root, const base::FilePath& file);
}  // namespace cm_browser::profile_crypto
#endif
