// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include <windows.h>

#include <aclapi.h>
#include <wincrypt.h>

#include <array>
#include <memory>
#include <string>
#include <utility>
#include <vector>

#include "base/base64.h"
#include "base/compiler_specific.h"
#include "base/containers/span.h"
#include "base/files/file_enumerator.h"
#include "base/files/file_path.h"
#include "base/files/file_util.h"
#include "base/files/scoped_temp_dir.h"
#include "base/functional/bind.h"
#include "base/json/json_reader.h"
#include "base/json/json_writer.h"
#include "base/feature_list.h"
#include "base/test/scoped_feature_list.h"
#include "base/test/task_environment.h"
#include "base/threading/thread_restrictions.h"
#include "base/win/scoped_handle.h"
#include "base/win/security_util.h"
#include "base/win/sid.h"
#include "chrome/common/cm_profile_crypto_dpapi_win.h"
#include "chrome/common/cm_profile_crypto_files.h"
#include "chrome/common/cm_profile_crypto_io.h"
#include "chrome/common/cm_profile_crypto_loader.h"
#include "chrome/common/cm_profile_crypto_marker.h"
#include "chrome/common/cm_profile_crypto_sql.h"
#include "chrome/common/cm_profile_key_provider.h"
#include "components/os_crypt/async/browser/os_crypt_async.h"
#include "components/os_crypt/async/common/algorithm.mojom.h"
#include "crypto/hash.h"
#include "services/preferences/tracked/device_id.h"
#include "services/preferences/tracked/pref_hash_calculator.h"
#include "testing/gtest/include/gtest/gtest.h"
#include "third_party/leveldatabase/src/include/leveldb/db.h"
#include "third_party/sqlite/sqlite3.h"

namespace cm_browser::profile_crypto {
namespace {
using Encryptor = scoped_refptr<os_crypt_async::Encryptor>;

class RawKey : public os_crypt_async::KeyProvider {
 public:
  explicit RawKey(uint8_t byte) { key_.fill(byte); }
  void GetKey(KeyCallback callback) override {
    std::move(callback).Run("v10", os_crypt_async::Encryptor::Key(
        key_, os_crypt_async::mojom::Algorithm::kAES256GCM));
  }
  bool UseForEncryption() override { return true; }
 private:
  std::array<uint8_t, 32> key_;
};

Encryptor Build(ProfileProviders providers) {
  os_crypt_async::OSCryptAsync factory(std::move(providers));
  Encryptor result;
  factory.GetInstance(base::BindOnce([](Encryptor* out, Encryptor value) {
    *out = std::move(value);
  }, &result));
  return result;
}

Encryptor Raw(uint8_t byte) {
  ProfileProviders providers;
  providers.emplace_back(10u, std::make_unique<RawKey>(byte));
  return Build(std::move(providers));
}

Encryptor Account(uint8_t byte) {
  ProfileKey key;
  key.bytes.fill(byte);
  ProfileProviders providers;
  providers.emplace_back(10u, AccountKeyProvider(std::move(key)));
  return Build(std::move(providers));
}

Encryptor Dpapi(const base::FilePath& root) {
  ProfileProviders providers;
  providers.emplace_back(10u, ExistingDpapiProfileKey(root));
  return Build(std::move(providers));
}

std::string WrappedLocalState(uint8_t byte) {
  std::array<uint8_t, 32> key;
  key.fill(byte);
  DATA_BLOB input{static_cast<DWORD>(key.size()), key.data()};
  DATA_BLOB output{};
  // Machine scope: a key-based SSH logon has no user master key to protect with.
  // CryptUnprotectData reads both scopes through the same call.
  CHECK(CryptProtectData(&input, nullptr, nullptr, nullptr, nullptr,
                         CRYPTPROTECT_UI_FORBIDDEN | CRYPTPROTECT_LOCAL_MACHINE, &output));
  std::string wrapped = "DPAPI";
  // SAFETY: CryptProtectData returned cbData bytes at pbData.
  wrapped += UNSAFE_BUFFERS(std::string(reinterpret_cast<const char*>(output.pbData), output.cbData));
  LocalFree(output.pbData);
  base::DictValue state;
  state.SetByDottedPath("os_crypt.encrypted_key", base::Base64Encode(wrapped));
  state.SetByDottedPath("os_crypt.audit_enabled", true);
  state.Set("kept", "value");
  return *base::WriteJson(state);
}

class CmProfileCryptoWindows : public testing::Test {
 protected:
  void SetUp() override {
    ASSERT_EQ(sqlite3_initialize(), SQLITE_OK);
    ASSERT_TRUE(dir_.CreateUniqueTempDir());
    root_ = base::MakeLongFilePath(dir_.GetPath());
    ASSERT_TRUE(SafeRoot(root_));
  }
  base::FilePath Write(const char* name, const std::string& bytes) {
    const auto file = root_.AppendASCII(name);
    EXPECT_TRUE(base::CreateDirectory(file.DirName()));
    EXPECT_TRUE(base::WriteFile(file, bytes));
    return file;
  }
  void Cookies(const base::FilePath& path, const std::string& blob) {
    ASSERT_TRUE(base::CreateDirectory(path.DirName()));
    sqlite3* db = nullptr;
    ASSERT_EQ(sqlite3_open(path.AsUTF8Unsafe().c_str(), &db), SQLITE_OK);
    ASSERT_EQ(sqlite3_exec(db,
        "CREATE TABLE meta(key TEXT PRIMARY KEY,value INTEGER);"
        "INSERT INTO meta VALUES('version',24);"
        "CREATE TABLE cookies(host_key TEXT,value TEXT,encrypted_value BLOB);",
        nullptr, nullptr, nullptr), SQLITE_OK);
    sqlite3_stmt* statement = nullptr;
    ASSERT_EQ(sqlite3_prepare_v2(db, "INSERT INTO cookies VALUES('copy.invalid','',?)",
                                 -1, &statement, nullptr), SQLITE_OK);
    ASSERT_EQ(sqlite3_bind_blob(statement, 1, blob.data(), static_cast<int>(blob.size()),
                                SQLITE_TRANSIENT), SQLITE_OK);
    ASSERT_EQ(sqlite3_step(statement), SQLITE_DONE);
    sqlite3_finalize(statement);
    ASSERT_EQ(sqlite3_close(db), SQLITE_OK);
  }
  std::string Cipher(const base::FilePath& path) {
    sqlite3* db = nullptr;
    EXPECT_EQ(sqlite3_open(path.AsUTF8Unsafe().c_str(), &db), SQLITE_OK);
    sqlite3_stmt* statement = nullptr;
    EXPECT_EQ(sqlite3_prepare_v2(db, "SELECT encrypted_value FROM cookies", -1, &statement, nullptr), SQLITE_OK);
    EXPECT_EQ(sqlite3_step(statement), SQLITE_ROW);
    std::string value;
    if (const auto* data = static_cast<const char*>(sqlite3_column_blob(statement, 0))) {
      value.assign(data, static_cast<size_t>(sqlite3_column_bytes(statement, 0)));
    }
    sqlite3_finalize(statement);
    sqlite3_close(db);
    return value;
  }
  int CookieCount(const base::FilePath& path) {
    sqlite3* db = nullptr;
    EXPECT_EQ(sqlite3_open(path.AsUTF8Unsafe().c_str(), &db), SQLITE_OK);
    sqlite3_stmt* statement = nullptr;
    EXPECT_EQ(sqlite3_prepare_v2(db, "SELECT count(*) FROM cookies", -1, &statement, nullptr), SQLITE_OK);
    EXPECT_EQ(sqlite3_step(statement), SQLITE_ROW);
    const int count = sqlite3_column_int(statement, 0);
    sqlite3_finalize(statement);
    sqlite3_close(db);
    return count;
  }
  std::string DomainBound(const std::string& secret) {
    auto hash = crypto::hash::Sha256("copy.invalid");
    std::string plaintext(reinterpret_cast<const char*>(hash.data()), hash.size());
    return plaintext + secret;
  }
  // Grants Everyone write access through a real DACL entry.
  bool GrantEveryone(const base::FilePath& path) {
    PACL old_acl = nullptr, new_acl = nullptr;
    PSECURITY_DESCRIPTOR descriptor = nullptr;
    if (GetNamedSecurityInfoW(path.value().c_str(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION,
                              nullptr, nullptr, &old_acl, nullptr, &descriptor) != ERROR_SUCCESS) {
      return false;
    }
    wchar_t everyone[] = L"Everyone";
    EXPLICIT_ACCESSW access = {};
    access.grfAccessPermissions = FILE_GENERIC_WRITE;
    access.grfAccessMode = GRANT_ACCESS;
    access.Trustee.TrusteeForm = TRUSTEE_IS_NAME;
    access.Trustee.ptstrName = everyone;
    bool success = SetEntriesInAclW(1, &access, old_acl, &new_acl) == ERROR_SUCCESS &&
        SetNamedSecurityInfoW(const_cast<wchar_t*>(path.value().c_str()), SE_FILE_OBJECT,
                              DACL_SECURITY_INFORMATION, nullptr, nullptr, new_acl, nullptr) == ERROR_SUCCESS;
    LocalFree(new_acl);
    LocalFree(descriptor);
    return success;
  }
  base::test::TaskEnvironment environment_;
  base::ScopedTempDir dir_;
  base::FilePath root_;
};

TEST_F(CmProfileCryptoWindows, ReadsTheLegacyKeyWrappedWithDpapi) {
  Write("Local State", WrappedLocalState(7));
  auto source = Dpapi(root_);
  ASSERT_TRUE(source);
  ASSERT_TRUE(source->IsEncryptionAvailable());
  std::string cipher, plain;
  ASSERT_TRUE(Raw(7)->EncryptString("legacy", &cipher));
  EXPECT_TRUE(cipher.starts_with("v10"));
  ASSERT_TRUE(source->DecryptString(cipher, &plain));
  EXPECT_EQ(plain, "legacy");
  ASSERT_TRUE(Raw(8)->EncryptString("other", &cipher));
  EXPECT_FALSE(source->DecryptString(cipher, &plain));
}

TEST_F(CmProfileCryptoWindows, MissingOrForeignLegacyKeysAreUnavailable) {
  EXPECT_FALSE(Dpapi(root_)->IsEncryptionAvailable());
  const auto state = root_.AppendASCII("Local State");
  for (const std::string& text : {
           std::string("not json"),
           std::string("{\"os_crypt\":{}}"),
           std::string("{\"os_crypt\":{\"encrypted_key\":\"!!!\"}}"),
           "{\"os_crypt\":{\"encrypted_key\":\"" + base::Base64Encode("DPAPI") + "\"}}",
           "{\"os_crypt\":{\"encrypted_key\":\"" + base::Base64Encode("APPB-hardware-bound") + "\"}}",
           "{\"os_crypt\":{\"encrypted_key\":\"" + base::Base64Encode("DPAPInot a real blob") + "\"}}"}) {
    ASSERT_TRUE(base::WriteFile(state, text));
    EXPECT_FALSE(Dpapi(root_)->IsEncryptionAvailable()) << text;
  }
}

TEST_F(CmProfileCryptoWindows, RekeysALegacyCopyAndDropsTheMachineKey) {
  Write("Local State", WrappedLocalState(7));
  const auto cookies = root_.AppendASCII("Default\\Network\\Cookies");
  std::string cipher;
  ASSERT_TRUE(Raw(7)->EncryptString(DomainBound("secret"), &cipher));
  Cookies(cookies, cipher);
  ASSERT_TRUE(LegacyProfile(root_));
  auto source = Dpapi(root_);
  auto target = Account(9);
  Result result;
  ASSERT_TRUE(RewriteFiles(root_, "device", "device", *source, *target, result)) << result.error;
  const auto rewritten = Cipher(cookies);
  EXPECT_TRUE(rewritten.starts_with("cm1"));
  std::string plain;
  ASSERT_TRUE(target->DecryptString(rewritten, &plain));
  EXPECT_EQ(plain, DomainBound("secret"));
  EXPECT_FALSE(source->DecryptString(rewritten, &plain));
  EXPECT_EQ(result.stores["cookies"], 1u);
  auto state = Read(root_.AppendASCII("Local State"), kMaxFile);
  ASSERT_TRUE(state);
  auto parsed = base::JSONReader::ReadDict(*state, base::JSON_PARSE_RFC);
  ASSERT_TRUE(parsed);
  EXPECT_FALSE(parsed->contains("os_crypt"));
  EXPECT_EQ(*parsed->FindString("kept"), "value");
  EXPECT_FALSE(LegacyProfile(root_));
}

TEST_F(CmProfileCryptoWindows, LeavesOutAppBoundCookiesAndRefusesUnknownCiphertext) {
  const auto cookies = root_.AppendASCII("Default\\Cookies");
  Cookies(cookies, "v20" + std::string(60, 'x'));
  auto source = Raw(7);
  auto target = Account(9);
  Result result;
  ASSERT_TRUE(RewriteFiles(root_, "a", "b", *source, *target, result)) << result.error;
  EXPECT_EQ(result.left_out, (std::set<std::string>{"app_bound_cookie"}));
  EXPECT_EQ(result.left_out_sites, (std::set<std::string>{"copy.invalid"}));
  EXPECT_EQ(CookieCount(cookies), 0);
  ASSERT_TRUE(base::DeleteFile(cookies));

  const auto web = root_.AppendASCII("Default\\Web Data");
  sqlite3* db = nullptr;
  ASSERT_EQ(sqlite3_open(web.AsUTF8Unsafe().c_str(), &db), SQLITE_OK);
  std::string gcm;
  ASSERT_TRUE(source->EncryptString("hidden", &gcm));
  ASSERT_GE(gcm.size(), 31u);
  ASSERT_EQ(sqlite3_exec(db, "CREATE TABLE meta(key TEXT PRIMARY KEY,value INTEGER);"
      "INSERT INTO meta VALUES('version',1);CREATE TABLE unknown_blob(value BLOB);",
      nullptr, nullptr, nullptr), SQLITE_OK);
  sqlite3_stmt* statement = nullptr;
  ASSERT_EQ(sqlite3_prepare_v2(db, "INSERT INTO unknown_blob VALUES(?)", -1, &statement, nullptr), SQLITE_OK);
  ASSERT_EQ(sqlite3_bind_blob(statement, 1, gcm.data(), static_cast<int>(gcm.size()), SQLITE_TRANSIENT), SQLITE_OK);
  ASSERT_EQ(sqlite3_step(statement), SQLITE_DONE);
  sqlite3_finalize(statement);
  ASSERT_EQ(sqlite3_close(db), SQLITE_OK);
  Result unknown;
  EXPECT_FALSE(RewriteFiles(root_, "a", "b", *source, *target, unknown));
  EXPECT_EQ(unknown.error, "unsupported_encrypted_column");
}

TEST_F(CmProfileCryptoWindows, RefusesAppBoundPreferenceValues) {
  base::DictValue prefs;
  prefs.SetByDottedPath("sync.encryption_bootstrap_token",
      base::Base64Encode("v20" + std::string(60, 'x')));
  Write("Default\\Preferences", *base::WriteJson(prefs));
  auto source = Raw(7);
  auto target = Account(9);
  Result result;
  EXPECT_FALSE(RewriteFiles(root_, "a", "b", *source, *target, result));
  EXPECT_EQ(result.error, "device_bound_data");
}

TEST_F(CmProfileCryptoWindows, PreservesAUnicodeProfilePathThroughSqlAndMarker) {
  const auto unicode = root_.Append(L"\x5e33\x865f profile");
  ASSERT_TRUE(base::CreateDirectory(unicode));
  ASSERT_TRUE(SafeRoot(unicode));
  const auto cookies = unicode.AppendASCII("Default\\Cookies");
  std::string cipher;
  auto source = Raw(7);
  auto target = Account(9);
  ASSERT_TRUE(source->EncryptString(DomainBound("secret"), &cipher));
  Cookies(cookies, cipher);
  Result result;
  ASSERT_TRUE(RewriteFiles(unicode, "a", "b", *source, *target, result)) << result.error;
  EXPECT_TRUE(Cipher(cookies).starts_with("cm1"));
  Marker marker{std::string(32, '1'), std::string(32, '2'), "device"};
  ASSERT_TRUE(WriteMarker(unicode, marker, *target));
  EXPECT_TRUE(ReadMarker(unicode, *target, marker.account));
  EXPECT_TRUE(HasMarker(unicode));
}

TEST_F(CmProfileCryptoWindows, LegacyGuardInspectsWalWithoutChangingTheProfile) {
  const auto cookies = root_.AppendASCII("Default\\Network\\Cookies");
  std::string cipher;
  ASSERT_TRUE(Raw(7)->EncryptString(DomainBound("secret"), &cipher));
  Cookies(cookies, cipher);
  EXPECT_TRUE(LegacyProfile(root_));
  sqlite3* db = nullptr;
  ASSERT_EQ(sqlite3_open(cookies.AsUTF8Unsafe().c_str(), &db), SQLITE_OK);
  ASSERT_EQ(sqlite3_exec(db, "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;"
      "INSERT INTO cookies VALUES('wal.invalid','','v10x')", nullptr, nullptr, nullptr), SQLITE_OK);
  const auto wal = base::FilePath(cookies.value() + L"-wal");
  ASSERT_TRUE(base::PathExists(wal));
  // A second copy of the bytes keeps the WAL after the writer closes.
  std::string main_bytes, wal_bytes;
  ASSERT_TRUE(base::ReadFileToString(cookies, &main_bytes));
  ASSERT_TRUE(base::ReadFileToString(wal, &wal_bytes));
  const auto copied = root_.AppendASCII("Default\\Cookies");
  ASSERT_TRUE(base::WriteFile(copied, main_bytes));
  ASSERT_TRUE(base::WriteFile(base::FilePath(copied.value() + L"-wal"), wal_bytes));
  ASSERT_EQ(sqlite3_close(db), SQLITE_OK);
  ASSERT_TRUE(base::DeleteFile(cookies));
  ASSERT_TRUE(base::DeleteFile(wal));
  EXPECT_TRUE(LegacyProfile(root_));
  EXPECT_EQ(Read(copied, kMaxFile), main_bytes);
  EXPECT_EQ(Read(base::FilePath(copied.value() + L"-wal"), kMaxFile), wal_bytes);
  const auto directory = root_.AppendASCII("Default");
  base::FileEnumerator walk(directory, false, base::FileEnumerator::DIRECTORIES);
  for (auto path = walk.Next(); !path.empty(); path = walk.Next()) {
    EXPECT_EQ(path.BaseName().value(), L"Network");
  }
}

TEST_F(CmProfileCryptoWindows, RejectsLinksAndForeignWriters) {
  auto file = Write("Default\\Preferences", "{}");
  EXPECT_TRUE(Files(root_));
  const auto alias = root_.AppendASCII("hardlink");
  ASSERT_TRUE(CreateHardLinkW(alias.value().c_str(), file.value().c_str(), nullptr));
  EXPECT_FALSE(SafeFile(file));
  EXPECT_FALSE(Files(root_));
  ASSERT_TRUE(base::DeleteFile(alias));
  EXPECT_TRUE(Files(root_));
  ASSERT_TRUE(GrantEveryone(file));
  EXPECT_FALSE(SafeFile(file));
  EXPECT_FALSE(Read(file, kMaxFile));
  EXPECT_FALSE(Files(root_));
}

TEST_F(CmProfileCryptoWindows, AcceptsOnlyChromiumsOwnNetworkSandboxWriter) {
  // Real profiles carry exactly this SID on Default\\Network and its files.
  auto sandbox = base::win::Sid::FromNamedCapability(L"lpacChromeNetworkSandbox");
  EXPECT_EQ(sandbox.ToSddlString(),
            L"S-1-15-3-1024-1528657515-1944437972-2795272136-1227674495-"
            L"293963776-353393192-4060142787-1908764039");
  const auto network = root_.AppendASCII("Default\\Network");
  const auto cookies = network.AppendASCII("Cookies");
  std::string cipher;
  ASSERT_TRUE(Raw(7)->EncryptString(DomainBound("secret"), &cipher));
  Cookies(cookies, cipher);
  constexpr DWORD kMask = GENERIC_READ | GENERIC_WRITE | GENERIC_EXECUTE | DELETE;
  constexpr DWORD kInherit = CONTAINER_INHERIT_ACE | OBJECT_INHERIT_ACE;
  std::vector<base::win::Sid> allowed;
  allowed.push_back(std::move(sandbox));
  ASSERT_TRUE(base::win::GrantAccessToPath(network, allowed, kMask, kInherit));
  EXPECT_TRUE(SafeRoot(network));
  EXPECT_TRUE(SafeFile(cookies));
  EXPECT_TRUE(LegacyProfile(root_));
  EXPECT_TRUE(Files(root_));
  std::vector<base::win::Sid> other;
  other.push_back(base::win::Sid::FromNamedCapability(L"cmUnrelatedCapability"));
  ASSERT_TRUE(base::win::GrantAccessToPath(network, other, kMask, kInherit));
  EXPECT_FALSE(SafeRoot(network));
  EXPECT_FALSE(SafeFile(cookies));
  EXPECT_FALSE(LegacyProfile(root_));
  EXPECT_FALSE(Files(root_));
}

TEST_F(CmProfileCryptoWindows, RejectsReparsePointsWhenTheyCanBeCreated) {
  auto file = Write("Default\\Preferences", "{}");
  const auto linked = root_.AppendASCII("linked");
  // Without a symlink privilege the creation fails and this case has nothing to do.
  if (CreateSymbolicLinkW(linked.value().c_str(), file.value().c_str(),
                          SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE)) {
    EXPECT_FALSE(SafeFile(linked));
    EXPECT_FALSE(Files(root_));
  }
}

TEST_F(CmProfileCryptoWindows, IgnoresOnlyTheRootSingletonLockDuringPreflight) {
  const auto lock = root_.AppendASCII("lockfile");
  base::win::ScopedHandle held(CreateFileW(lock.value().c_str(), GENERIC_WRITE, FILE_SHARE_READ,
      nullptr, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL | FILE_FLAG_DELETE_ON_CLOSE, nullptr));
  ASSERT_TRUE(held.is_valid());
  EXPECT_TRUE(EmptyProfile(root_));
  Write("cm-diagnostic-stderr.log", "own diagnostic");
  EXPECT_TRUE(EmptyProfile(root_));
  held.Close();
  Write("Default\\lockfile", "not the singleton");
  EXPECT_FALSE(EmptyProfile(root_));
}

TEST_F(CmProfileCryptoWindows, ReplacesAtomicallyAndLeavesNoTemporaryFile) {
  const auto file = root_.AppendASCII("CM Profile Key");
  ASSERT_TRUE(Replace(file, "first"));
  ASSERT_TRUE(Replace(file, "second"));
  EXPECT_EQ(Read(file, kMaxFile), "second");
  auto files = Files(root_);
  ASSERT_TRUE(files);
  EXPECT_EQ(files->size(), 1u);
  EXPECT_FALSE(Read(file, 3));
}

// Preflight runs before FeatureList registration, where a real core crashes on
// any feature access. These tests keep that exact state around the real calls.
class NoFeatureList {
 public:
  NoFeatureList() {
    features_.InitWithNullFeatureAndFieldTrialLists();
    base::FeatureList::FailOnFeatureAccessWithoutFeatureList();
  }
  ~NoFeatureList() { base::FeatureList::ResetEarlyFeatureAccessTrackerForTesting(); }

 private:
  base::test::ScopedFeatureList features_;
  base::ScopedAllowBaseSyncPrimitivesForTesting allow_;
};

Encryptor EarlyDpapi(const base::FilePath& root) {
  return LoadProfileEncryptor(base::BindOnce(
      [](base::FilePath root, scoped_refptr<base::SingleThreadTaskRunner>) {
        ProfileProviders providers;
        providers.emplace_back(10u, ExistingDpapiProfileKey(root));
        return providers;
      }, root), base::Seconds(30));
}

Encryptor EarlyAccount(uint8_t byte) {
  return LoadProfileEncryptor(base::BindOnce(
      [](uint8_t byte, scoped_refptr<base::SingleThreadTaskRunner>) {
        ProfileKey key;
        key.bytes.fill(byte);
        ProfileProviders providers;
        providers.emplace_back(10u, AccountKeyProvider(std::move(key)));
        return providers;
      }, byte), base::Seconds(30));
}

// A Secure Preferences file authenticated by both the HMAC and the encrypted hash.
std::string AuthenticatedPreferences(const os_crypt_async::Encryptor& encryptor,
                                     const std::string& device) {
  const PrefHashCalculator hash("", device);
  const base::Value homepage("https://owned.invalid/");
  base::DictValue preferences;
  preferences.Set("homepage", homepage.Clone());
  base::DictValue macs;
  macs.Set("homepage", hash.CalculateHmac("homepage", &homepage));
  const auto encrypted = hash.CalculateEncryptedHash("homepage", &homepage, &encryptor);
  CHECK(encrypted);
  macs.Set("homepage_encrypted_hash", *encrypted);
  base::DictValue filtered;
  filtered.Set("homepage_encrypted_hash", *encrypted);
  const auto super_encrypted = hash.CalculateEncryptedHash("", &filtered, &encryptor);
  CHECK(super_encrypted);
  const auto super = hash.CalculateHmac("", &macs);
  preferences.SetByDottedPath("protection.macs", std::move(macs));
  preferences.SetByDottedPath("protection.super_mac", super);
  preferences.SetByDottedPath("protection.super_encrypted_hash", *super_encrypted);
  return *base::WriteJson(preferences);
}

TEST_F(CmProfileCryptoWindows, RekeysEveryStoreBeforeFeatureListRegistration) {
  Write("Local State", WrappedLocalState(7));
  auto legacy = Raw(7);
  std::string cookie, login, token, bookmarks;
  ASSERT_TRUE(legacy->EncryptString(DomainBound("secret"), &cookie));
  ASSERT_TRUE(legacy->EncryptString("password", &login));
  ASSERT_TRUE(legacy->EncryptString("1234567", &token));
  ASSERT_TRUE(legacy->EncryptString("{\"roots\":{}}", &bookmarks));
  const auto cookies = root_.AppendASCII("Default\\Network\\Cookies");
  Cookies(cookies, cookie);
  const auto logins = root_.AppendASCII("Default\\Login Data");
  sqlite3* db = nullptr;
  ASSERT_EQ(sqlite3_open(logins.AsUTF8Unsafe().c_str(), &db), SQLITE_OK);
  ASSERT_EQ(sqlite3_exec(db, "CREATE TABLE meta(key TEXT PRIMARY KEY,value INTEGER);"
      "INSERT INTO meta VALUES('version',1);CREATE TABLE logins(password_value BLOB);",
      nullptr, nullptr, nullptr), SQLITE_OK);
  sqlite3_stmt* statement = nullptr;
  ASSERT_EQ(sqlite3_prepare_v2(db, "INSERT INTO logins VALUES(?)", -1, &statement, nullptr), SQLITE_OK);
  ASSERT_EQ(sqlite3_bind_blob(statement, 1, login.data(), static_cast<int>(login.size()), SQLITE_TRANSIENT), SQLITE_OK);
  ASSERT_EQ(sqlite3_step(statement), SQLITE_DONE);
  sqlite3_finalize(statement);
  ASSERT_EQ(sqlite3_close(db), SQLITE_OK);
  const auto gcm = root_.AppendASCII("Default\\GCM Store");
  ASSERT_TRUE(base::CreateDirectory(gcm));
  {
    leveldb::Options options;
    options.create_if_missing = true;
    leveldb::DB* raw = nullptr;
    ASSERT_TRUE(leveldb::DB::Open(options, gcm.AsUTF8Unsafe(), &raw).ok());
    std::unique_ptr<leveldb::DB> store(raw);
    ASSERT_TRUE(store->Put({}, "device_token_key", token).ok());
  }
  Write("Default\\EncryptedBookmarks2", bookmarks);
  std::string device;
  ASSERT_EQ(GetDeterministicMachineSpecificId(&device), MachineIdStatus::SUCCESS);
  const auto preferences = Write("Default\\Secure Preferences",
                                 AuthenticatedPreferences(*legacy, device));
  Encryptor target;
  {
    NoFeatureList early;
    EXPECT_TRUE(LegacyProfile(root_));
    EXPECT_FALSE(HasMarker(root_));
    auto source = EarlyDpapi(root_);
    ASSERT_TRUE(source);
    ASSERT_TRUE(source->IsDecryptionAvailable());
    target = EarlyAccount(9);
    ASSERT_TRUE(target);
    ASSERT_TRUE(target->IsEncryptionAvailable());
    Result result;
    ASSERT_TRUE(RewriteFiles(root_, device, device, *source, *target, result)) << result.error;
    const Marker marker{std::string(32, '1'), std::string(32, '2'), device};
    ASSERT_TRUE(WriteMarker(root_, marker, *target));
    EXPECT_TRUE(ReadMarker(root_, *target, marker.account));
  }
  std::string plain;
  ASSERT_TRUE(target->DecryptString(Cipher(cookies), &plain));
  EXPECT_EQ(plain, DomainBound("secret"));
  const auto rewritten = Read(preferences, kMaxFile);
  ASSERT_TRUE(rewritten);
  auto parsed = base::JSONReader::ReadDict(*rewritten, base::JSON_PARSE_RFC);
  ASSERT_TRUE(parsed);
  const PrefHashCalculator hash("", device);
  const base::Value homepage("https://owned.invalid/");
  EXPECT_EQ(hash.ValidateEncryptedHash(
      "homepage", &homepage, *parsed->FindStringByDottedPath("protection.macs.homepage_encrypted_hash"),
      target.get()), PrefHashCalculator::VALID_ENCRYPTED);
}

TEST_F(CmProfileCryptoWindows, MovedAccountProfileRebindsBeforeFeatureListRegistration) {
  auto account = Account(9);
  const auto preferences = Write("Default\\Secure Preferences",
                                 AuthenticatedPreferences(*account, "old-device"));
  {
    NoFeatureList early;
    Result result;
    ASSERT_TRUE(RebindPreferences(root_, "old-device", "new-device", *account, result)) << result.error;
  }
  const auto rewritten = Read(preferences, kMaxFile);
  ASSERT_TRUE(rewritten);
  auto parsed = base::JSONReader::ReadDict(*rewritten, base::JSON_PARSE_RFC);
  ASSERT_TRUE(parsed);
  const PrefHashCalculator hash("", "new-device");
  const base::Value homepage("https://owned.invalid/");
  EXPECT_EQ(hash.ValidateEncryptedHash(
      "homepage", &homepage, *parsed->FindStringByDottedPath("protection.macs.homepage_encrypted_hash"),
      account.get()), PrefHashCalculator::VALID_ENCRYPTED);
}

TEST_F(CmProfileCryptoWindows, WeakHashStaysRejectedWithAndWithoutFeatureList) {
  ProfileProviders providers;
  providers.emplace_back(20u, AccountKeyProvider([] {
    ProfileKey key;
    key.bytes.fill(9);
    return key;
  }()));
  providers.emplace_back(10u, std::make_unique<RawKey>(7));
  auto both = Build(std::move(providers));
  ASSERT_TRUE(both);
  const PrefHashCalculator hash("", "device");
  const base::Value value("value");
  const auto weak = hash.CalculateEncryptedHash("path", &value, Raw(7).get());
  ASSERT_TRUE(weak);
  const auto strong = hash.CalculateEncryptedHash("path", &value, both.get());
  ASSERT_TRUE(strong);
  EXPECT_EQ(hash.ValidateEncryptedHash("path", &value, *weak, both.get()),
            PrefHashCalculator::WEAK_HASH_ENCRYPTED);
  EXPECT_EQ(hash.ValidateEncryptedHash("path", &value, *strong, both.get()),
            PrefHashCalculator::VALID_ENCRYPTED);
  {
    NoFeatureList early;
    EXPECT_EQ(hash.ValidateEncryptedHash("path", &value, *weak, both.get()),
              PrefHashCalculator::WEAK_HASH_ENCRYPTED);
    EXPECT_EQ(hash.ValidateEncryptedHash("path", &value, *strong, both.get()),
              PrefHashCalculator::VALID_ENCRYPTED);
  }
}

TEST_F(CmProfileCryptoWindows, LegacyWalGuardCleansUpBeforeFeatureListRegistration) {
  const auto cookies = root_.AppendASCII("Default\\Cookies");
  std::string cipher;
  ASSERT_TRUE(Raw(7)->EncryptString(DomainBound("secret"), &cipher));
  const auto writer = root_.AppendASCII("Default\\Writer");
  Cookies(writer, cipher);
  sqlite3* db = nullptr;
  ASSERT_EQ(sqlite3_open(writer.AsUTF8Unsafe().c_str(), &db), SQLITE_OK);
  ASSERT_EQ(sqlite3_exec(db, "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;"
      "INSERT INTO cookies VALUES('wal.invalid','','v10x')", nullptr, nullptr, nullptr), SQLITE_OK);
  std::string main_bytes, wal_bytes;
  ASSERT_TRUE(base::ReadFileToString(writer, &main_bytes));
  ASSERT_TRUE(base::ReadFileToString(base::FilePath(writer.value() + L"-wal"), &wal_bytes));
  ASSERT_TRUE(base::WriteFile(cookies, main_bytes));
  ASSERT_TRUE(base::WriteFile(base::FilePath(cookies.value() + L"-wal"), wal_bytes));
  ASSERT_EQ(sqlite3_close(db), SQLITE_OK);
  ASSERT_TRUE(base::DeleteFile(writer));
  {
    NoFeatureList early;
    EXPECT_TRUE(LegacyProfile(root_));
  }
  base::FileEnumerator walk(root_.AppendASCII("Default"), false, base::FileEnumerator::DIRECTORIES);
  EXPECT_TRUE(walk.Next().empty());
}
}  // namespace
}  // namespace cm_browser::profile_crypto
