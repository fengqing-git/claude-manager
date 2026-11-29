// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "components/os_crypt/common/keychain_password_mac.h"

#include <CoreFoundation/CoreFoundation.h>

#include <atomic>
#include <memory>

#include "base/feature_list.h"
#include "base/functional/bind.h"
#include "base/run_loop.h"
#include "base/task/current_thread.h"
#include "base/task/single_thread_task_runner.h"
#include "base/test/scoped_feature_list.h"
#include "base/test/task_environment.h"
#include "base/threading/thread_restrictions.h"
#include "chrome/common/cm_profile_crypto_loader.h"
#include "components/os_crypt/async/common/algorithm.mojom.h"
#include "crypto/apple/fake_keychain_v2.h"
#include "testing/gtest/include/gtest/gtest.h"

TEST(CmProfileReadOnlyKeychain, MissingOrDeniedNeverCreatesASecret) {
  for (OSStatus error : {errSecItemNotFound, errSecAuthFailed, errSecNotAvailable}) {
    crypto::apple::FakeKeychainV2 keychain("account-copy-test");
    keychain.set_find_generic_result(error);
    KeychainPassword password(keychain);
    EXPECT_TRUE(password.GetPassword(false).empty());
    EXPECT_FALSE(keychain.called_add_generic());
  }
}

TEST(CmProfileReadOnlyKeychain, ExistingSecretIsReadWithoutMutation) {
  crypto::apple::FakeKeychainV2 keychain("account-copy-test");
  keychain.set_find_generic_result(noErr);
  KeychainPassword password(keychain);
  EXPECT_EQ(password.GetPassword(false), keychain.GetEncryptionPassword());
  EXPECT_FALSE(keychain.called_add_generic());
}

TEST(CmProfileReadOnlyKeychain, DefaultCreationPolicyRetainsNormalBrowserBehavior) {
  crypto::apple::FakeKeychainV2 keychain("account-copy-test");
  keychain.set_find_generic_result(errSecItemNotFound);
  KeychainPassword password(keychain);
  EXPECT_FALSE(password.GetPassword().empty());
  EXPECT_TRUE(keychain.called_add_generic());
}

namespace cm_browser {
namespace {
struct AsyncObservation {
  std::atomic<int> replies{0};
  std::atomic<bool> non_ui_nested{false};
};

class AsyncProvider : public os_crypt_async::KeyProvider {
 public:
  AsyncProvider(uint8_t key, bool available, base::TimeDelta delay,
                std::shared_ptr<AsyncObservation> observation)
      : key_(key), available_(available), delay_(delay), observation_(std::move(observation)) {}
  void GetKey(KeyCallback callback) override {
    base::SingleThreadTaskRunner::GetCurrentDefault()->PostDelayedTask(
        FROM_HERE, base::BindOnce([](KeyCallback callback, uint8_t key, bool available,
                                    std::shared_ptr<AsyncObservation> observation) {
          observation->non_ui_nested.store(!base::CurrentUIThread::IsSet() &&
              base::RunLoop::IsNestedOnCurrentThread() && !base::FeatureList::GetInstance());
          ++observation->replies;
          if (!available) {
            std::move(callback).Run("v10", base::unexpected(KeyError::kTemporarilyUnavailable));
            return;
          }
          std::array<uint8_t, 16> bytes;
          bytes.fill(key);
          std::move(callback).Run("v10", os_crypt_async::Encryptor::Key(
              bytes, os_crypt_async::mojom::Algorithm::kAES128CBC));
        }, std::move(callback), key_, available_, observation_), delay_);
  }
  bool UseForEncryption() override { return true; }
 private:
  uint8_t key_;
  bool available_;
  base::TimeDelta delay_;
  std::shared_ptr<AsyncObservation> observation_;
};

ProfileProviderFactory Providers(uint8_t key, bool available, base::TimeDelta delay,
                                 std::shared_ptr<AsyncObservation> observation) {
  return base::BindOnce([](uint8_t key, bool available, base::TimeDelta delay,
                          std::shared_ptr<AsyncObservation> observation,
                          scoped_refptr<base::SingleThreadTaskRunner> runner) {
    EXPECT_TRUE(runner->RunsTasksInCurrentSequence());
    EXPECT_FALSE(base::CurrentUIThread::IsSet());
    ProfileProviders providers;
    providers.emplace_back(1u, std::make_unique<AsyncProvider>(
        key, available, delay, std::move(observation)));
    return providers;
  }, key, available, delay, std::move(observation));
}

TEST(CmProfileEarlyAsync, InitializesTwoKeysWithoutPumpingMainUiOrFeatures) {
  base::test::SingleThreadTaskEnvironment environment(
      base::test::TaskEnvironment::MainThreadType::UI);
  auto ui = std::make_shared<std::atomic<int>>(0);
  auto native = std::make_shared<std::atomic<int>>(0);
  environment.GetMainThreadTaskRunner()->PostTask(FROM_HERE,
      base::BindOnce([](std::shared_ptr<std::atomic<int>> value) { ++*value; }, ui));
  CFRunLoopPerformBlock(CFRunLoopGetMain(), kCFRunLoopDefaultMode, ^{ ++*native; });
  CFRunLoopWakeUp(CFRunLoopGetMain());
  auto source_observation = std::make_shared<AsyncObservation>();
  auto target_observation = std::make_shared<AsyncObservation>();
  {
    base::test::ScopedFeatureList features;
    features.InitWithNullFeatureAndFieldTrialLists();
    base::FeatureList::FailOnFeatureAccessWithoutFeatureList();
    base::ScopedAllowBaseSyncPrimitivesForTesting allow;
    auto source = LoadProfileEncryptor(Providers(3, true, {}, source_observation), base::Seconds(5));
    auto target = LoadProfileEncryptor(Providers(4, true, {}, target_observation), base::Seconds(5));
    ASSERT_TRUE(source);
    ASSERT_TRUE(target);
    EXPECT_TRUE(source->IsEncryptionAvailable());
    EXPECT_TRUE(target->IsEncryptionAvailable());
    EXPECT_TRUE(source_observation->non_ui_nested.load());
    EXPECT_TRUE(target_observation->non_ui_nested.load());
    EXPECT_EQ(source_observation->replies.load(), 1);
    EXPECT_EQ(target_observation->replies.load(), 1);
    std::string ciphertext, plaintext;
    EXPECT_TRUE(source->EncryptString("synthetic", &ciphertext));
    EXPECT_TRUE(source->DecryptString(ciphertext, &plaintext));
    EXPECT_FALSE(target->DecryptString(ciphertext, &plaintext));
    EXPECT_EQ(ui->load(), 0);
    EXPECT_EQ(native->load(), 0);
    EXPECT_EQ(base::FeatureList::GetEarlyAccessedFeatureForTesting(), nullptr);
  }
  environment.RunUntilIdle();
  CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0, true);
  EXPECT_EQ(ui->load(), 1);
  EXPECT_EQ(native->load(), 1);
}

TEST(CmProfileEarlyAsync, MissingKeyRemainsUnavailableWithoutMainUiDispatch) {
  base::test::SingleThreadTaskEnvironment environment(
      base::test::TaskEnvironment::MainThreadType::UI);
  base::test::ScopedFeatureList features;
  features.InitWithNullFeatureAndFieldTrialLists();
  base::FeatureList::FailOnFeatureAccessWithoutFeatureList();
  base::ScopedAllowBaseSyncPrimitivesForTesting allow;
  auto observation = std::make_shared<AsyncObservation>();
  auto result = LoadProfileEncryptor(Providers(3, false, {}, observation), base::Seconds(5));
  ASSERT_TRUE(result);
  EXPECT_FALSE(result->IsEncryptionAvailable());
  EXPECT_FALSE(result->EncryptString("synthetic").has_value());
  std::string plaintext;
  os_crypt_async::Encryptor::DecryptFlags flags;
  EXPECT_FALSE(result->DecryptString("v10" + std::string(16, 'x'), &plaintext, &flags));
  EXPECT_TRUE(flags.temporarily_unavailable);
  EXPECT_TRUE(observation->non_ui_nested.load());
  EXPECT_EQ(base::FeatureList::GetEarlyAccessedFeatureForTesting(), nullptr);
}

TEST(CmProfileEarlyAsync, TimedOutAsyncReplyCannotReplaceTheNextKey) {
  base::test::SingleThreadTaskEnvironment environment(
      base::test::TaskEnvironment::MainThreadType::UI);
  base::test::ScopedFeatureList features;
  features.InitWithNullFeatureAndFieldTrialLists();
  base::FeatureList::FailOnFeatureAccessWithoutFeatureList();
  base::ScopedAllowBaseSyncPrimitivesForTesting allow;
  auto timed_out = std::make_shared<AsyncObservation>();
  EXPECT_FALSE(LoadProfileEncryptor(Providers(3, true, base::Milliseconds(40), timed_out),
                                   base::Milliseconds(10)));
  auto next = std::make_shared<AsyncObservation>();
  auto result = LoadProfileEncryptor(Providers(4, true, base::Milliseconds(60), next), base::Seconds(5));
  ASSERT_TRUE(result);
  EXPECT_TRUE(result->IsEncryptionAvailable());
  EXPECT_EQ(timed_out->replies.load(), 1);
  EXPECT_EQ(next->replies.load(), 1);
  EXPECT_TRUE(next->non_ui_nested.load());
  EXPECT_EQ(base::FeatureList::GetEarlyAccessedFeatureForTesting(), nullptr);
}
}  // namespace
}  // namespace cm_browser
