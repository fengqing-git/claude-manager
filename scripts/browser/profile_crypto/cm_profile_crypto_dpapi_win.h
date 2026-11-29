// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#ifndef CHROME_COMMON_CM_PROFILE_CRYPTO_DPAPI_WIN_H_
#define CHROME_COMMON_CM_PROFILE_CRYPTO_DPAPI_WIN_H_

#include <memory>

#include "base/files/file_path.h"
#include "components/os_crypt/async/browser/key_provider.h"

namespace cm_browser {
std::unique_ptr<os_crypt_async::KeyProvider> ExistingDpapiProfileKey(
    const base::FilePath& root);
}  // namespace cm_browser
#endif
