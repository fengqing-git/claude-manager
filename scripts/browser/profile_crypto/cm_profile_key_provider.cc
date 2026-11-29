// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "chrome/common/cm_profile_key_provider.h"

#include <utility>

#include "base/check.h"
#include "chrome/common/cm_browser_mode.h"
#include "components/os_crypt/async/common/algorithm.mojom.h"

namespace cm_browser {
namespace {
class AccountProvider final : public os_crypt_async::KeyProvider {
 public:
  explicit AccountProvider(ProfileKey key) : key_(std::move(key)) {}
  void GetKey(KeyCallback callback) override {
    CHECK(!used_);
    used_ = true;
    std::move(callback).Run("cm1", os_crypt_async::Encryptor::Key(
        key_.bytes, os_crypt_async::mojom::Algorithm::kAES256GCM));
    key_ = ProfileKey();
  }
  bool UseForEncryption() override { return true; }
 private:
  ProfileKey key_;
  bool used_ = false;
};
}  // namespace

std::unique_ptr<os_crypt_async::KeyProvider> AccountKeyProvider(ProfileKey key) {
  return std::make_unique<AccountProvider>(std::move(key));
}

bool ConfigureProfileProviders(ProfileProviders& providers) {
  if (!IsManaged() || ProfileEncryptionVersion() != 1) { return false; }
  CHECK(providers.empty());
  providers.emplace_back(100u, AccountKeyProvider(TakeProfileEncryptionKey()));
  return true;
}
}  // namespace cm_browser
