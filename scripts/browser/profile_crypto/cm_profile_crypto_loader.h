// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#ifndef CHROME_COMMON_CM_PROFILE_CRYPTO_LOADER_H_
#define CHROME_COMMON_CM_PROFILE_CRYPTO_LOADER_H_

#include "base/functional/callback.h"
#include "base/task/single_thread_task_runner.h"
#include "base/time/time.h"
#include "chrome/common/cm_profile_key_provider.h"
#include "components/os_crypt/async/common/encryptor.h"

namespace cm_browser {
using ProfileProviderFactory = base::OnceCallback<ProfileProviders(
    scoped_refptr<base::SingleThreadTaskRunner>)>;
scoped_refptr<os_crypt_async::Encryptor> LoadProfileEncryptor(
    ProfileProviderFactory providers, base::TimeDelta timeout);
}  // namespace cm_browser
#endif
