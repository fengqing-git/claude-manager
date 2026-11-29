// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#ifndef CHROME_COMMON_CM_PROFILE_CRYPTO_READONLY_SQL_H_
#define CHROME_COMMON_CM_PROFILE_CRYPTO_READONLY_SQL_H_
#include "base/files/file_path.h"
#include "base/functional/function_ref.h"
struct sqlite3;
namespace cm_browser::profile_crypto {
bool WithReadonlyDatabase(const base::FilePath& path,
                          base::FunctionRef<bool(sqlite3*)> inspect);
}  // namespace cm_browser::profile_crypto
#endif
