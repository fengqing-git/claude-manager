// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "chrome/common/cm_profile_crypto_files.h"
#include "chrome/common/cm_profile_crypto_marker.h"

#include <sys/stat.h>
#include <unistd.h>

#include <map>
#include <memory>
#include <string>

#include "base/base64.h"
#include "base/feature_list.h"
#include "base/files/file_enumerator.h"
#include "base/files/file_util.h"
#include "base/files/scoped_temp_dir.h"
#include "base/functional/bind.h"
#include "base/test/scoped_feature_list.h"
#include "base/test/task_environment.h"
#include "chrome/common/cm_profile_crypto_prefs.h"
#include "chrome/common/cm_profile_crypto_readonly_sql.h"
#include "chrome/common/cm_profile_key_provider.h"
#include "components/os_crypt/async/browser/os_crypt_async.h"
#include "services/preferences/tracked/pref_hash_calculator.h"
#include "testing/gtest/include/gtest/gtest.h"
#include "third_party/leveldatabase/src/include/leveldb/db.h"
#include "third_party/sqlite/sqlite3.h"

namespace cm_browser::profile_crypto {
namespace {
scoped_refptr<os_crypt_async::Encryptor> AccountEncryptor(uint8_t byte) {
  ProfileKey key;
  key.bytes.fill(byte);
  ProfileProviders providers;
  providers.emplace_back(1u, AccountKeyProvider(std::move(key)));
  os_crypt_async::OSCryptAsync factory(std::move(providers));
  scoped_refptr<os_crypt_async::Encryptor> result;
  factory.GetInstance(base::BindOnce([](scoped_refptr<os_crypt_async::Encryptor>* out,
                                      scoped_refptr<os_crypt_async::Encryptor> value) {
    *out = std::move(value);
  }, &result));
  return result;
}

class CmProfileLegacyGuard : public testing::Test {
 protected:
  void SetUp() override {
    ASSERT_EQ(sqlite3_initialize(), SQLITE_OK);
    ASSERT_TRUE(dir_.CreateUniqueTempDir());
    root_ = base::MakeAbsoluteFilePath(dir_.GetPath());
    ASSERT_TRUE(base::SetPosixFilePermissions(root_, 0700));
  }
  base::FilePath Write(const char* name, const std::string& text) {
    auto path = root_.AppendASCII(name);
    EXPECT_TRUE(base::CreateDirectory(path.DirName()));
    EXPECT_TRUE(base::WriteFile(path, text));
    return path;
  }
  std::map<std::string, std::string> Snapshot() {
    std::map<std::string, std::string> result;
    base::FileEnumerator walk(root_, true, base::FileEnumerator::FILES |
        base::FileEnumerator::DIRECTORIES | base::FileEnumerator::SHOW_SYM_LINKS);
    for (auto path = walk.Next(); !path.empty(); path = walk.Next()) {
      struct stat info;
      EXPECT_EQ(lstat(path.value().c_str(), &info), 0);
      std::string bytes;
      if (S_ISLNK(info.st_mode)) {
        base::FilePath destination;
        EXPECT_TRUE(base::ReadSymbolicLink(path, &destination));
        bytes = destination.value();
      } else if (S_ISREG(info.st_mode)) {
        EXPECT_TRUE(base::ReadFileToString(path, &bytes));
      }
      result[path.value()] = std::to_string(info.st_mode) + ":" + bytes;
    }
    EXPECT_EQ(walk.GetError(), base::File::FILE_OK);
    return result;
  }
  void ExpectUnchanged(bool expected) {
    auto before = Snapshot();
    EXPECT_EQ(LegacyProfile(root_), expected);
    EXPECT_EQ(Snapshot(), before);
  }
  base::test::TaskEnvironment environment_;
  base::ScopedTempDir dir_;
  base::FilePath root_;
};

TEST_F(CmProfileLegacyGuard, IgnoresOpaqueLinksAndCipherNamesWithoutChangingProfile) {
  Write("Default/Preferences", "{\"homepage\":\"cm1 user content\"}");
  auto source = Write("Default/IndexedDB/owned/Cookies", "cm1" + std::string(100, 'x'));
  auto target = root_.AppendASCII("Default/IndexedDB/owned/hardlink");
  ASSERT_EQ(link(source.value().c_str(), target.value().c_str()), 0);
  ASSERT_TRUE(base::CreateSymbolicLink(root_.AppendASCII("missing"),
                                     root_.AppendASCII("Default/IndexedDB/owned/symlink")));
  ASSERT_TRUE(base::CreateSymbolicLink(root_.AppendASCII("missing"),
                                     root_.AppendASCII("Default/File System")));
  ExpectUnchanged(true);
}

TEST_F(CmProfileLegacyGuard, ReadsSqliteWalFromPrivateCopyWithoutWritingSource) {
  auto path = root_.AppendASCII("Default/Network/Cookies");
  ASSERT_TRUE(base::CreateDirectory(path.DirName()));
  sqlite3* raw = nullptr;
  ASSERT_EQ(sqlite3_open(path.value().c_str(), &raw), SQLITE_OK);
  std::unique_ptr<sqlite3, decltype(&sqlite3_close)> db(raw, sqlite3_close);
  ASSERT_EQ(sqlite3_exec(db.get(), "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;"
      "CREATE TABLE cookies(encrypted_value BLOB);"
      "INSERT INTO cookies VALUES(CAST('v10ordinary' AS BLOB));", nullptr, nullptr, nullptr), SQLITE_OK);
  ASSERT_TRUE(base::PathExists(base::FilePath(path.value() + "-wal")));
  ExpectUnchanged(true);
  EXPECT_TRUE(WithReadonlyDatabase(path, [](sqlite3* copy) {
    return sqlite3_exec(copy, "DELETE FROM cookies", nullptr, nullptr, nullptr) == SQLITE_READONLY;
  }));
  ExpectUnchanged(true);
  ASSERT_EQ(sqlite3_exec(db.get(), "UPDATE cookies SET encrypted_value=CAST('cm1account' AS BLOB)",
                        nullptr, nullptr, nullptr), SQLITE_OK);
  ExpectUnchanged(false);
}

TEST_F(CmProfileLegacyGuard, ReadsLevelDbTablesAndWalWithoutOpeningDatabase) {
  auto path = root_.AppendASCII("Default/GCM Store");
  ASSERT_TRUE(base::CreateDirectory(path));
  leveldb::Options options;
  options.create_if_missing = true;
  leveldb::DB* raw = nullptr;
  ASSERT_TRUE(leveldb::DB::Open(options, path.value(), &raw).ok());
  std::unique_ptr<leveldb::DB> db(raw);
  ASSERT_TRUE(db->Put({}, "device_token_key", "v10legacy").ok());
  ASSERT_TRUE(db->Put({}, "device_aid_key", "cm1-plain-account-id").ok());
  db->CompactRange(nullptr, nullptr);
  ExpectUnchanged(true);
  ASSERT_TRUE(db->Put({}, "device_token_key", "cm1account").ok());
  ExpectUnchanged(false);
  db->CompactRange(nullptr, nullptr);
  ExpectUnchanged(false);
}

TEST_F(CmProfileLegacyGuard, RejectsCorruptOwnedTableButIgnoresOpaqueWebsiteTable) {
  Write("Default/IndexedDB/owned/000001.ldb", "not a Chromium credential store");
  ExpectUnchanged(true);
  Write("Default/Sync Data/LevelDB/000001.ldb", "corrupt table");
  ExpectUnchanged(false);
}

TEST_F(CmProfileLegacyGuard, FreshAccountAllowsOnlyOwnedStartupHistogram) {
  Write("BrowserMetrics/BrowserMetrics-1234ABCD-1234.pma", std::string(4 << 20, '\0'));
  ASSERT_TRUE(base::CreateDirectory(root_.AppendASCII("tmp")));
  auto before = Snapshot();
  EXPECT_TRUE(EmptyProfile(root_));
  EXPECT_EQ(Snapshot(), before);
  Write("Default/Preferences", "{}");
  EXPECT_FALSE(EmptyProfile(root_));
}

TEST_F(CmProfileLegacyGuard, OtherMetricPathsAndSizesRemainExistingData) {
  auto pma = Write("BrowserMetrics/BrowserMetrics-1234ABCD-1234.pma", "not four MiB");
  EXPECT_FALSE(EmptyProfile(root_));
  ASSERT_TRUE(base::DeleteFile(pma));
  Write("BrowserMetrics/website.pma", std::string(4 << 20, '\0'));
  EXPECT_FALSE(EmptyProfile(root_));
}

TEST_F(CmProfileLegacyGuard, LinkedStartupHistogramCannotBypassFreshProfileCheck) {
  auto pma = Write("BrowserMetrics/BrowserMetrics-1234ABCD-1234.pma", std::string(4 << 20, '\0'));
  auto alias = root_.AppendASCII("alias");
  ASSERT_EQ(link(pma.value().c_str(), alias.value().c_str()), 0);
  EXPECT_FALSE(EmptyProfile(root_));
  ASSERT_TRUE(base::DeleteFile(alias));
  ASSERT_TRUE(base::DeleteFile(pma));
  ASSERT_TRUE(base::CreateSymbolicLink(root_.AppendASCII("outside"), pma));
  EXPECT_FALSE(EmptyProfile(root_));
}

TEST_F(CmProfileLegacyGuard, WritesAndReadsMarkerBeforeFeatureRegistration) {
  auto key = AccountEncryptor(13), other = AccountEncryptor(14);
  ASSERT_TRUE(key);
  ASSERT_TRUE(other);
  base::test::ScopedFeatureList features;
  features.InitWithNullFeatureAndFieldTrialLists();
  ASSERT_EQ(base::FeatureList::GetInstance(), nullptr);
  base::FeatureList::FailOnFeatureAccessWithoutFeatureList();
  Marker marker{std::string(32, 'a'), std::string(32, 'b'), "owned-device"};
  ASSERT_TRUE(WriteMarker(root_, marker, *key));
  auto decoded = ReadMarker(root_, *key, marker.account);
  ASSERT_TRUE(decoded);
  EXPECT_EQ(decoded->account, marker.account);
  EXPECT_EQ(decoded->nonce, marker.nonce);
  EXPECT_EQ(decoded->device, marker.device);
  EXPECT_FALSE(ReadMarker(root_, *other, marker.account));
  EXPECT_FALSE(ReadMarker(root_, *key, std::string(32, 'c')));
  EXPECT_EQ(base::FeatureList::GetEarlyAccessedFeatureForTesting(), nullptr);
}

TEST_F(CmProfileLegacyGuard, RekeysEncryptedPreferencesBeforeFeatureRegistration) {
  auto source = AccountEncryptor(13), target = AccountEncryptor(14);
  ASSERT_TRUE(source);
  ASSERT_TRUE(target);
  base::test::ScopedFeatureList features;
  features.InitWithNullFeatureAndFieldTrialLists();
  ASSERT_EQ(base::FeatureList::GetInstance(), nullptr);
  base::FeatureList::FailOnFeatureAccessWithoutFeatureList();
  base::DictValue prefs;
  prefs.Set("homepage", "https://owned.invalid/");
  std::string token;
  ASSERT_TRUE(source->EncryptString("synthetic-token", &token));
  prefs.SetByDottedPath("sync.encryption_bootstrap_token",
      base::Base64EncodeEarlyStartup(base::as_byte_span(token)));
  PrefHashCalculator old_hash("", "old-device");
  auto hash = old_hash.CalculateEncryptedHash("homepage", prefs.Find("homepage"), source.get());
  ASSERT_TRUE(hash);
  prefs.SetByDottedPath("protection.macs.homepage_encrypted_hash", *hash);
  auto* macs = prefs.FindDictByDottedPath("protection.macs");
  auto proof = old_hash.CalculateEncryptedHash("", macs, source.get());
  ASSERT_TRUE(proof);
  prefs.SetByDottedPath("protection.super_mac", old_hash.CalculateHmac("", macs));
  prefs.SetByDottedPath("protection.super_encrypted_hash", *proof);
  Result result;
  ASSERT_TRUE(RewritePreferences(prefs, "old-device", "new-device", *source, *target, result));
  const auto* encoded = prefs.FindStringByDottedPath("sync.encryption_bootstrap_token");
  ASSERT_TRUE(encoded);
  std::string cipher, plain;
  ASSERT_TRUE(base::Base64Decode(*encoded, &cipher));
  ASSERT_TRUE(target->DecryptString(cipher, &plain));
  EXPECT_EQ(plain, "synthetic-token");
  EXPECT_FALSE(source->DecryptString(cipher, &plain));
  PrefHashCalculator new_hash("", "new-device");
  const auto* new_hash_text = prefs.FindStringByDottedPath("protection.macs.homepage_encrypted_hash");
  ASSERT_TRUE(new_hash_text);
  EXPECT_EQ(new_hash.ValidateEncryptedHash("homepage", prefs.Find("homepage"),
      *new_hash_text, target.get()), PrefHashCalculator::VALID_ENCRYPTED);
  EXPECT_EQ(base::FeatureList::GetEarlyAccessedFeatureForTesting(), nullptr);
}

TEST_F(CmProfileLegacyGuard, RejectsInvalidEarlyBase64WithoutFeatureRegistration) {
  auto key = AccountEncryptor(13);
  ASSERT_TRUE(key);
  Write("CM Profile Key", R"({"format":1,"chromium_major":156,"tag":"cm1","proof":"%%%"})");
  base::test::ScopedFeatureList features;
  features.InitWithNullFeatureAndFieldTrialLists();
  ASSERT_EQ(base::FeatureList::GetInstance(), nullptr);
  base::FeatureList::FailOnFeatureAccessWithoutFeatureList();
  EXPECT_FALSE(ReadMarker(root_, *key, std::string(32, 'a')));
  base::DictValue prefs;
  prefs.SetByDottedPath("sync.encryption_bootstrap_token", "%%%invalid");
  Result result;
  EXPECT_FALSE(RewritePreferences(prefs, "device", "device", *key, *key, result));
  EXPECT_EQ(result.error, "unsupported_preferences_encryption");
  EXPECT_EQ(base::FeatureList::GetEarlyAccessedFeatureForTesting(), nullptr);
}
}  // namespace
}  // namespace cm_browser::profile_crypto
