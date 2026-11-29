// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "chrome/common/cm_profile_key_provider.h"

#include "base/base64.h"
#include "base/functional/bind.h"
#include "base/test/task_environment.h"
#include "components/os_crypt/async/browser/os_crypt_async.h"
#include "components/os_crypt/async/common/algorithm.mojom.h"
#include "services/preferences/tracked/dictionary_hash_store_contents.h"
#include "services/preferences/tracked/pref_hash_store_impl.h"
#include "services/preferences/tracked/pref_hash_store_transaction.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace cm_browser {
namespace {
using ValueState = prefs::mojom::TrackedPreferenceValidationDelegate::ValueState;

class SyntheticLegacyKey : public os_crypt_async::KeyProvider {
 public:
  void GetKey(KeyCallback callback) override {
    std::array<uint8_t, 16> key{};
    key.fill(4);
    std::move(callback).Run("v10", os_crypt_async::Encryptor::Key(
        key, os_crypt_async::mojom::Algorithm::kAES128CBC));
  }
  bool UseForEncryption() override { return true; }
};

scoped_refptr<os_crypt_async::Encryptor> Encryptor(bool legacy) {
  ProfileProviders providers;
  if (legacy) { providers.emplace_back(1u, std::make_unique<SyntheticLegacyKey>()); }
  else {
    ProfileKey key;
    key.bytes.fill(8);
    providers.emplace_back(1u, AccountKeyProvider(std::move(key)));
  }
  os_crypt_async::OSCryptAsync factory(std::move(providers));
  scoped_refptr<os_crypt_async::Encryptor> result;
  factory.GetInstance(base::BindOnce([](scoped_refptr<os_crypt_async::Encryptor>* out,
                                        scoped_refptr<os_crypt_async::Encryptor> value) {
    *out = std::move(value);
  }, &result));
  return result;
}

TEST(CmProfilePreferenceConsumer, AcceptsAuthenticatedProofWithIndependentNonces) {
  base::test::TaskEnvironment environment;
  for (bool legacy : {true, false}) {
    auto encryptor = Encryptor(legacy);
    ASSERT_TRUE(encryptor);
    PrefHashStoreImpl store("test-seed", false, true);
    base::DictValue data;
    DictionaryHashStoreContents contents(data);
    base::Value retained("retained");
    {
      auto write = store.BeginTransaction(&contents, encryptor);
      write->StoreEncryptedHash("retained", &retained);
    }
    const auto proof = contents.GetSuperEncryptedHash();
    ASSERT_FALSE(proof.empty());
    if (!legacy) {
      base::DictValue filtered;
      const auto* stored = data.FindStringByDottedPath("protection.macs.retained_encrypted_hash");
      ASSERT_TRUE(stored);
      filtered.Set("retained_encrypted_hash", *stored);
      EXPECT_NE(proof, store.ComputeEncryptedHash("", &filtered, encryptor.get()));
    }
    auto read = store.BeginTransaction(&contents, encryptor);
    base::Value added("new tracked setting");
    EXPECT_EQ(read->CheckValue("new_setting", &added), ValueState::TRUSTED_UNKNOWN_VALUE);
  }
}

TEST(CmProfilePreferenceConsumer, RejectsTamperedAuthenticatedProof) {
  base::test::TaskEnvironment environment;
  for (bool legacy : {true, false}) {
    auto encryptor = Encryptor(legacy);
    ASSERT_TRUE(encryptor);
    PrefHashStoreImpl store("test-seed", false, true);
    base::DictValue data;
    DictionaryHashStoreContents contents(data);
    base::Value retained("retained");
    {
      auto write = store.BeginTransaction(&contents, encryptor);
      write->StoreEncryptedHash("retained", &retained);
    }
    std::string raw;
    ASSERT_TRUE(base::Base64Decode(contents.GetSuperEncryptedHash(), &raw));
    ASSERT_GT(raw.size(), 16u);
    raw.back() ^= 1;
    contents.SetSuperEncryptedHash(base::Base64Encode(raw));
    auto read = store.BeginTransaction(&contents, encryptor);
    base::Value added("new tracked setting");
    EXPECT_EQ(read->CheckValue("new_setting", &added), ValueState::UNTRUSTED_UNKNOWN_VALUE);
  }
}
}  // namespace
}  // namespace cm_browser
