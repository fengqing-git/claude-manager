// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#ifndef CHROME_COMMON_CM_PROFILE_KEY_PROVIDER_H_
#define CHROME_COMMON_CM_PROFILE_KEY_PROVIDER_H_

#include <memory>
#include <utility>
#include <vector>

#include "chrome/common/cm_profile_crypto_config.h"
#include "components/os_crypt/async/browser/key_provider.h"

namespace cm_browser {
using ProfileProviders = std::vector<std::pair<size_t,
    std::unique_ptr<os_crypt_async::KeyProvider>>>;
std::unique_ptr<os_crypt_async::KeyProvider> AccountKeyProvider(ProfileKey key);
bool ConfigureProfileProviders(ProfileProviders& providers);
}  // namespace cm_browser
#endif
