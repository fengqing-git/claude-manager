// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#ifndef CHROME_COMMON_CM_PROFILE_CRYPTO_PREFS_H_
#define CHROME_COMMON_CM_PROFILE_CRYPTO_PREFS_H_
#include <string>
#include "base/values.h"
#include "chrome/common/cm_profile_crypto_value.h"
namespace cm_browser::profile_crypto {
bool HasAccountPreferenceData(const base::Value& value, const std::string& path = "");
bool RewritePreferences(base::DictValue& preferences,
                        const std::string& old_device,
                        const std::string& new_device,
                        const os_crypt_async::Encryptor& source,
                        const os_crypt_async::Encryptor& target,
                        Result& result);
}  // namespace cm_browser::profile_crypto
#endif
