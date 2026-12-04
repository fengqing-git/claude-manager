// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "chrome/common/cm_profile_crypto_files.h"

#include <cstring>
#include <memory>
#include <utility>
#include <unistd.h>

#include "base/base64.h"
#include "base/files/file_util.h"
#include "base/files/scoped_temp_dir.h"
#include "base/functional/bind.h"
#include "base/json/json_reader.h"
#include "base/json/json_writer.h"
#include "base/numerics/byte_conversions.h"
#include "base/strings/string_view_util.h"
#include "base/test/task_environment.h"
#include "chrome/common/cm_browser_config.h"
#include "chrome/common/cm_profile_crypto_io.h"
#include "chrome/common/cm_profile_crypto_marker.h"
#include "chrome/common/cm_profile_crypto_paths.h"
#include "chrome/common/cm_profile_crypto_sql.h"
#include "chrome/common/cm_profile_key_provider.h"
#include "components/os_crypt/async/browser/os_crypt_async.h"
#include "components/os_crypt/async/common/algorithm.mojom.h"
#include "components/sessions/core/session_command.h"
#include "crypto/hash.h"
#include "services/preferences/tracked/pref_hash_calculator.h"
#include "testing/gtest/include/gtest/gtest.h"
#include "third_party/sqlite/sqlite3.h"
#include "third_party/leveldatabase/src/include/leveldb/db.h"

namespace cm_browser::profile_crypto {
namespace {
class LegacyProvider : public os_crypt_async::KeyProvider {
 public:
  void GetKey(KeyCallback callback) override {
    std::array<uint8_t, 16> key{};
    key.fill(7);
    std::move(callback).Run("v10", os_crypt_async::Encryptor::Key(
        key, os_crypt_async::mojom::Algorithm::kAES128CBC));
  }
  bool UseForEncryption() override { return true; }
};

scoped_refptr<os_crypt_async::Encryptor> MakeEncryptor(int byte) {
  ProfileProviders providers;
  if (byte < 0) { providers.emplace_back(10u, std::make_unique<LegacyProvider>()); }
  else {
    ProfileKey key;
    key.bytes.fill(static_cast<uint8_t>(byte));
    providers.emplace_back(10u, AccountKeyProvider(std::move(key)));
  }
  os_crypt_async::OSCryptAsync factory(std::move(providers));
  scoped_refptr<os_crypt_async::Encryptor> result;
  factory.GetInstance(base::BindOnce([](scoped_refptr<os_crypt_async::Encryptor>* out,
                                        scoped_refptr<os_crypt_async::Encryptor> value) {
    *out = std::move(value);
  }, &result));
  return result;
}

class CmProfileCrypto : public testing::Test {
 protected:
  base::FilePath Root() const { return base::MakeAbsoluteFilePath(dir_.GetPath()); }
  void SetUp() override {
    ASSERT_EQ(sqlite3_initialize(), SQLITE_OK);
    ASSERT_TRUE(dir_.CreateUniqueTempDir());
    ASSERT_TRUE(base::SetPosixFilePermissions(Root(), 0700));
    old_ = MakeEncryptor(-1);
    target_ = MakeEncryptor(9);
    ASSERT_TRUE(old_);
    ASSERT_TRUE(target_);
  }
  std::string Encrypt(const std::string& text) {
    std::string cipher;
    EXPECT_TRUE(old_->EncryptString(text, &cipher));
    return cipher;
  }
  base::FilePath Write(const char* name, const std::string& bytes) {
    const auto file = Root().AppendASCII(name);
    EXPECT_TRUE(base::CreateDirectory(file.DirName()));
    EXPECT_TRUE(base::WriteFile(file, bytes));
    return file;
  }
  void Sql(const base::FilePath& path, const char* schema,
           const char* insert, const std::string& blob) {
    ASSERT_TRUE(base::CreateDirectory(path.DirName()));
    sqlite3* db = nullptr;
    ASSERT_EQ(sqlite3_open(path.value().c_str(), &db), SQLITE_OK);
    ASSERT_EQ(sqlite3_exec(db, schema, nullptr, nullptr, nullptr), SQLITE_OK);
    if (std::string_view(schema).find("CREATE TABLE meta") == std::string_view::npos) {
      ASSERT_EQ(sqlite3_exec(db, "CREATE TABLE meta(key TEXT PRIMARY KEY,value INTEGER);"
          "INSERT INTO meta VALUES('version',1)", nullptr, nullptr, nullptr), SQLITE_OK);
    }
    sqlite3_stmt* statement = nullptr;
    ASSERT_EQ(sqlite3_prepare_v2(db, insert, -1, &statement, nullptr), SQLITE_OK);
    ASSERT_EQ(sqlite3_bind_blob(statement, 1, blob.data(), static_cast<int>(blob.size()), SQLITE_TRANSIENT), SQLITE_OK);
    ASSERT_EQ(sqlite3_step(statement), SQLITE_DONE);
    sqlite3_finalize(statement);
    ASSERT_EQ(sqlite3_close(db), SQLITE_OK);
  }
  std::string Query(const base::FilePath& path, const char* sql) {
    sqlite3* db = nullptr;
    EXPECT_EQ(sqlite3_open_v2(path.value().c_str(), &db, SQLITE_OPEN_READONLY, nullptr), SQLITE_OK);
    sqlite3_stmt* statement = nullptr;
    EXPECT_EQ(sqlite3_prepare_v2(db, sql, -1, &statement, nullptr), SQLITE_OK);
    EXPECT_EQ(sqlite3_step(statement), SQLITE_ROW);
    auto* data = static_cast<const char*>(sqlite3_column_blob(statement, 0));
    std::string value(data, static_cast<size_t>(sqlite3_column_bytes(statement, 0)));
    sqlite3_finalize(statement);
    sqlite3_close(db);
    return value;
  }
  base::test::TaskEnvironment environment_;
  base::ScopedTempDir dir_;
  scoped_refptr<os_crypt_async::Encryptor> old_, target_;
};

TEST_F(CmProfileCrypto, CopiesSessionCookiesWithDomainBinding) {
  auto path = Root().AppendASCII("Default/Network/Cookies");
  auto hash = crypto::hash::Sha256("copy.invalid");
  std::string plaintext(base::as_string_view(hash));
  plaintext += "cookie-secret";
  Sql(path,
      "CREATE TABLE meta(key TEXT PRIMARY KEY,value INTEGER); INSERT INTO meta VALUES('version',24);"
      "CREATE TABLE cookies(host_key TEXT,value TEXT,encrypted_value BLOB,is_persistent INTEGER);",
      "INSERT INTO cookies VALUES('copy.invalid','',?,0)", Encrypt(plaintext));
  Result result;
  ASSERT_TRUE(RewriteFiles(Root(), "device-a", "device-b", *old_, *target_, result));
  auto cipher = Query(path, "SELECT encrypted_value FROM cookies");
  EXPECT_TRUE(cipher.starts_with("cm1"));
  std::string decoded;
  EXPECT_TRUE(target_->DecryptString(cipher, &decoded));
  EXPECT_EQ(decoded, plaintext);
  EXPECT_FALSE(old_->DecryptString(cipher, &decoded));
  EXPECT_EQ(Query(path, "SELECT CAST(is_persistent AS TEXT) FROM cookies"), "0");
  EXPECT_FALSE(LegacyProfile(Root()));
  EXPECT_EQ(result.stores["cookies"], 1u);
}

TEST_F(CmProfileCrypto, RejectsCorruptCookieWithoutPublishingPartialRow) {
  auto path = Root().AppendASCII("Default/Cookies");
  Sql(path,
      "CREATE TABLE meta(key TEXT PRIMARY KEY,value INTEGER); INSERT INTO meta VALUES('version',24);"
      "CREATE TABLE cookies(host_key TEXT,value TEXT,encrypted_value BLOB);",
      "INSERT INTO cookies VALUES('copy.invalid','',?)", "v10broken");
  Result result;
  EXPECT_FALSE(RewriteFiles(Root(), "a", "a", *old_, *target_, result));
  EXPECT_EQ(Query(path, "SELECT encrypted_value FROM cookies"), "v10broken");
  EXPECT_FALSE(HasMarker(Root()));
}

TEST_F(CmProfileCrypto, RekeysPasswordNotesAndWebTokens) {
  const auto login = Root().AppendASCII("Default/Login Data");
  Sql(login, "CREATE TABLE logins(password_value BLOB); CREATE TABLE password_notes(value BLOB);",
      "INSERT INTO logins VALUES(?)", Encrypt("password"));
  sqlite3* db = nullptr;
  ASSERT_EQ(sqlite3_open(login.value().c_str(), &db), SQLITE_OK);
  auto note = Encrypt("note");
  sqlite3_stmt* s = nullptr;
  ASSERT_EQ(sqlite3_prepare_v2(db, "INSERT INTO password_notes VALUES(?)", -1, &s, nullptr), SQLITE_OK);
  ASSERT_EQ(sqlite3_bind_blob(s, 1, note.data(), static_cast<int>(note.size()), SQLITE_TRANSIENT), SQLITE_OK);
  ASSERT_EQ(sqlite3_step(s), SQLITE_DONE);
  sqlite3_finalize(s);
  sqlite3_close(db);
  auto web = Root().AppendASCII("Default/Web Data");
  Sql(web, "CREATE TABLE token_service(encrypted_token BLOB);",
      "INSERT INTO token_service VALUES(?)", Encrypt("refresh-token"));
  Result result;
  ASSERT_TRUE(RewriteFiles(Root(), "a", "b", *old_, *target_, result));
  std::string clear;
  EXPECT_TRUE(target_->DecryptString(Query(login, "SELECT password_value FROM logins"), &clear));
  EXPECT_EQ(clear, "password");
  EXPECT_TRUE(target_->DecryptString(Query(login, "SELECT value FROM password_notes"), &clear));
  EXPECT_EQ(clear, "note");
  EXPECT_TRUE(target_->DecryptString(Query(web, "SELECT encrypted_token FROM token_service"), &clear));
  EXPECT_EQ(clear, "refresh-token");
}

TEST_F(CmProfileCrypto, RejectsUnknownEncryptedColumns) {
  auto web = Root().AppendASCII("Default/Web Data");
  Sql(web, "CREATE TABLE unknown_secret(value BLOB);", "INSERT INTO unknown_secret VALUES(?)", Encrypt("secret"));
  Result result;
  EXPECT_FALSE(RewriteFiles(Root(), "a", "a", *old_, *target_, result));
  EXPECT_EQ(result.error, "unsupported_encrypted_column");
  EXPECT_TRUE(result.left_out.empty());
}

TEST_F(CmProfileCrypto, LeavesOutDeviceBoundSignInsAndNamesTheirSites) {
  const auto enclave = Write("Default/passkey_enclave_state", "opaque-device-state");
  const auto sessions = Root().AppendASCII("Default/Network/Device Bound Sessions");
  Sql(sessions, "CREATE TABLE dbsc_session_tbl(key TEXT PRIMARY KEY,proto BLOB);"
      "INSERT INTO dbsc_session_tbl VALUES('https://youtube.com',x'01');"
      "INSERT INTO dbsc_session_tbl VALUES('bad site/',x'01');",
      "INSERT INTO dbsc_session_tbl VALUES('https://Google.com',?)", "bound-key");
  const auto web = Root().AppendASCII("Default/Web Data");
  Sql(web, "CREATE TABLE token_service(service TEXT,encrypted_token BLOB,binding_key BLOB);"
      "INSERT INTO token_service VALUES('free',NULL,NULL);",
      "INSERT INTO token_service VALUES('bound',?,x'01')", Encrypt("refresh-token"));
  Result result;
  ASSERT_TRUE(RewriteFiles(Root(), "a", "a", *old_, *target_, result)) << result.error;
  EXPECT_FALSE(base::PathExists(enclave));
  EXPECT_FALSE(base::PathExists(sessions));
  EXPECT_EQ(Query(web, "SELECT group_concat(service) FROM token_service"), "free");
  EXPECT_EQ(result.left_out,
            (std::set<std::string>{"chrome_sign_in", "device_session", "passkeys"}));
  EXPECT_EQ(result.left_out_sites, (std::set<std::string>{"google.com", "youtube.com"}));
}

TEST_F(CmProfileCrypto, LeavesOutAHalfWrittenDeviceSessionStoreWithoutNamingSites) {
  const auto sessions = Root().AppendASCII("Default/Network/Device Bound Sessions");
  Sql(sessions, "CREATE TABLE dbsc_session_tbl(key TEXT PRIMARY KEY,proto BLOB);",
      "INSERT INTO dbsc_session_tbl VALUES('https://google.com',?)", "bound-key");
  const auto journal = Write("Default/Network/Device Bound Sessions-journal", "stale");
  Result result;
  ASSERT_TRUE(RewriteFiles(Root(), "a", "a", *old_, *target_, result)) << result.error;
  EXPECT_FALSE(base::PathExists(sessions));
  EXPECT_FALSE(base::PathExists(journal));
  EXPECT_EQ(result.left_out, (std::set<std::string>{"device_session"}));
  EXPECT_TRUE(result.left_out_sites.empty());
}

TEST_F(CmProfileCrypto, KeepsAnEmptyDeviceSessionStore) {
  const auto sessions = Root().AppendASCII("Default/Network/Device Bound Sessions");
  Sql(sessions, "CREATE TABLE dbsc_session_tbl(key TEXT PRIMARY KEY,proto BLOB);",
      "INSERT INTO meta VALUES('unused',?)", "0");
  Result result;
  ASSERT_TRUE(RewriteFiles(Root(), "a", "a", *old_, *target_, result)) << result.error;
  EXPECT_TRUE(base::PathExists(sessions));
  EXPECT_TRUE(result.left_out.empty());
}

TEST_F(CmProfileCrypto, RekeysTextPasswordSyncMetadataAcrossIndependentCopyKeys) {
  auto path = Root().AppendASCII("Default/Login Data");
  Sql(path, "CREATE TABLE sync_entities_metadata(storage_key TEXT PRIMARY KEY,metadata VARCHAR NOT NULL);",
      "INSERT INTO sync_entities_metadata VALUES('owned',CAST(? AS TEXT))", Encrypt("sync-metadata"));
  ASSERT_TRUE(LegacyProfile(Root()));
  Result first;
  ASSERT_TRUE(RewriteFiles(Root(), "a", "b", *old_, *target_, first));
  auto first_cipher = Query(path, "SELECT metadata FROM sync_entities_metadata");
  EXPECT_EQ(Query(path, "SELECT typeof(metadata) FROM sync_entities_metadata"), "text");
  std::string clear;
  ASSERT_TRUE(target_->DecryptString(first_cipher, &clear));
  EXPECT_EQ(clear, "sync-metadata");
  EXPECT_FALSE(old_->DecryptString(first_cipher, &clear));
  EXPECT_FALSE(LegacyProfile(Root()));
  auto imported = MakeEncryptor(10);
  Result second;
  ASSERT_TRUE(RewriteFiles(Root(), "b", "c", *target_, *imported, second));
  auto imported_cipher = Query(path, "SELECT metadata FROM sync_entities_metadata");
  EXPECT_NE(imported_cipher, first_cipher);
  EXPECT_EQ(Query(path, "SELECT typeof(metadata) FROM sync_entities_metadata"), "text");
  ASSERT_TRUE(imported->DecryptString(imported_cipher, &clear));
  EXPECT_EQ(clear, "sync-metadata");
  EXPECT_FALSE(target_->DecryptString(imported_cipher, &clear));
}

TEST_F(CmProfileCrypto, PreservesAndAuthenticatesSecurePreferencesAcrossDevices) {
  base::DictValue prefs;
  prefs.SetByDottedPath("extensions.settings.fixture.state", 1);
  prefs.SetByDottedPath("sync.encryption_bootstrap_token", base::Base64Encode(Encrypt("sync-key")));
  PrefHashCalculator old_hash("", "device-a");
  auto* value = prefs.FindByDottedPath("extensions.settings.fixture");
  prefs.SetByDottedPath("protection.macs.extensions.settings.fixture",
      old_hash.CalculateHmac("extensions.settings.fixture", value));
  prefs.SetByDottedPath("protection.super_mac", old_hash.CalculateHmac("", prefs.FindDictByDottedPath("protection.macs")));
  auto text = base::WriteJson(prefs);
  ASSERT_TRUE(text);
  auto file = Write("Default/Secure Preferences", *text);
  Result result;
  ASSERT_TRUE(RewriteFiles(Root(), "device-a", "device-b", *old_, *target_, result));
  auto output = Read(file, kMaxFile);
  auto rewritten = output ? base::JSONReader::ReadDict(*output, base::JSON_PARSE_RFC) : std::nullopt;
  ASSERT_TRUE(rewritten);
  PrefHashCalculator new_hash("", "device-b");
  EXPECT_EQ(new_hash.ValidateHmac("extensions.settings.fixture",
      rewritten->FindByDottedPath("extensions.settings.fixture"),
      *rewritten->FindStringByDottedPath("protection.macs.extensions.settings.fixture")), PrefHashCalculator::VALID_HMAC);
  EXPECT_EQ(rewritten->FindIntByDottedPath("extensions.settings.fixture.state"), 1);
}

TEST_F(CmProfileCrypto, RejectsChangedProtectedPreferences) {
  base::DictValue prefs;
  prefs.Set("homepage", "https://owned.invalid/");
  prefs.SetByDottedPath("protection.macs.homepage", std::string(64, '0'));
  Write("Default/Secure Preferences", *base::WriteJson(prefs));
  Result result;
  EXPECT_FALSE(RewriteFiles(Root(), "device-a", "device-b", *old_, *target_, result));
  EXPECT_EQ(result.error, "preferences_hash_mismatch");
}

TEST_F(CmProfileCrypto, RekeysEncryptedSessionFramesBookmarksAndNigori) {
  std::string session = "SNSS";
  uint32_t version = 5;
  session.append(base::as_string_view(base::U32ToNativeEndian(version)));
  const std::string payload = "session-command";
  sessions::SessionCommand original(12, payload.size());
  original.contents().copy_from(base::as_byte_span(payload));
  auto frame = original.Serialize(old_.get());
  session.append(base::as_string_view(frame));
  auto session_file = Write("Default/Sessions_Encrypted/Session_1", session);
  auto bookmarks = Write("Default/EncryptedBookmarks2", Encrypt("{\"roots\":{}}"));
  auto nigori = Write("Default/Sync Data/Nigori.bin", Encrypt("nigori-synthetic-proto"));
  auto domains = Write("Default/local_domains_data.pb", Encrypt("domains-synthetic-proto"));
  Result result;
  ASSERT_TRUE(RewriteFiles(Root(), "a", "a", *old_, *target_, result));
  auto new_session = Read(session_file, kMaxFile);
  ASSERT_TRUE(new_session);
  auto new_frame = base::as_byte_span(*new_session).subspan(8u);
  EXPECT_EQ(sessions::SessionCommand::GetSerializedSize(new_frame, true), new_frame.size());
  auto restored = sessions::SessionCommand::Deserialize(new_frame, target_.get());
  ASSERT_TRUE(restored);
  EXPECT_EQ(*restored, original);
  std::string plaintext;
  EXPECT_TRUE(target_->DecryptString(*Read(domains, kMaxFile), &plaintext));
  EXPECT_EQ(plaintext, "domains-synthetic-proto");
  EXPECT_TRUE(target_->DecryptString(*Read(bookmarks, kMaxFile), &plaintext));
  EXPECT_EQ(plaintext, "{\"roots\":{}}");
  EXPECT_TRUE(target_->DecryptString(*Read(nigori, kMaxFile), &plaintext));
  EXPECT_EQ(plaintext, "nigori-synthetic-proto");
}

TEST_F(CmProfileCrypto, RejectsEscapingLevelDbManifestBeforeOpeningDatabase) {
  auto outside = Write("Default/outside", "unchanged");
  for (const char* name : {"../outside\n", "MANIFEST-1\\x\n", "MANIFEST-1\nmore\n", "MANIFEST-1 \n"}) {
    Write("Default/GCM Store/CURRENT", name);
    Result result;
    EXPECT_FALSE(RewriteFiles(Root(), "a", "b", *old_, *target_, result));
    EXPECT_EQ(result.error, "unsafe_sync_manifest");
  }
  EXPECT_EQ(Read(outside, kMaxFile), "unchanged");
}

TEST_F(CmProfileCrypto, MarkerRejectsOtherKeyAndTampering) {
  Marker marker{std::string(32, '1'), std::string(32, '2'), "device-a"};
  ASSERT_TRUE(WriteMarker(Root(), marker, *target_));
  auto loaded = ReadMarker(Root(), *target_, marker.account);
  ASSERT_TRUE(loaded);
  EXPECT_EQ(loaded->nonce, marker.nonce);
  EXPECT_FALSE(ReadMarker(Root(), *target_, std::string(32, '3')));
  Marker imported{std::string(32, '3'), marker.nonce, marker.device};
  ASSERT_TRUE(WriteMarker(Root(), imported, *target_));
  EXPECT_TRUE(ReadMarker(Root(), *target_, imported.account));
  EXPECT_FALSE(ReadMarker(Root(), *target_, marker.account));
  ASSERT_TRUE(WriteMarker(Root(), marker, *target_));
  auto wrong = MakeEncryptor(10);
  EXPECT_FALSE(ReadMarker(Root(), *wrong, marker.account));
  EXPECT_FALSE(EmptyProfile(Root()));
  auto path = Root().AppendASCII("CM Profile Key");
  ASSERT_TRUE(Replace(path, "{\"format\":1,\"tag\":\"cm1\",\"proof\":\"bad\",\"chromium_major\":156}"));
  EXPECT_FALSE(ReadMarker(Root(), *target_, marker.account));
}

TEST_F(CmProfileCrypto, RejectsSymlinkAndHardLinkedProfileInputs) {
  auto file = Write("Default/Preferences", "{}");
  ASSERT_TRUE(base::CreateSymbolicLink(file, Root().AppendASCII("escaped")));
  EXPECT_FALSE(Files(Root()));
  ASSERT_TRUE(base::DeleteFile(Root().AppendASCII("escaped")));
  ASSERT_EQ(link(file.value().c_str(), Root().AppendASCII("hardlink").value().c_str()), 0);
  EXPECT_FALSE(Files(Root()));
}

TEST_F(CmProfileCrypto, RequiresExplicitEncryptionAndRejectsDuplicateSecrets) {
  const std::string base = R"({"v":1,"op":"configure","account":"11111111111111111111111111111111","name":"Copy","color":"#123456","algorithm":1,"seed":"1111111111111111111111111111111111111111111111111111111111111111","url":"about:blank","language":"en-US","timezone":"UTC","geo_latitude":null,"geo_longitude":null,"geo_accuracy":null)";
  EXPECT_FALSE(ParseConfiguration(base + "}"));
  EXPECT_TRUE(ParseConfiguration(base + ",\"encryption\":{\"version\":0}}"));
  EXPECT_FALSE(ParseConfiguration(base + ",\"encryption\":{\"version\":0,\"version\":1}}"));
  EXPECT_FALSE(ParseConfiguration(base + ",\"encryption\":{\"version\":1}}"));
  const auto valid = base + ",\"encryption\":{\"version\":1,\"key\":\"" + std::string(64, 'a') + "\"}}";
  EXPECT_TRUE(ParseConfiguration(valid));
}

TEST_F(CmProfileCrypto, KeepsPlainCm1NamesAndPreferenceText) {
  auto path = Root().AppendASCII("Default/Login Data");
  Sql(path, "CREATE TABLE logins(username_value TEXT,password_value BLOB);",
      "INSERT INTO logins VALUES('cm1-user',?)", Encrypt("password"));
  Write("Default/Preferences", "{\"homepage\":\"cm1 ordinary text Y20x\"}");
  EXPECT_TRUE(LegacyProfile(Root()));
  Result result;
  ASSERT_TRUE(RewriteFiles(Root(), "a", "b", *old_, *target_, result));
  EXPECT_EQ(Query(path, "SELECT username_value FROM logins"), "cm1-user");
}

TEST_F(CmProfileCrypto, RekeysOnlyTheGcmCredentialAndKeepsMetadata) {
  auto path = Root().AppendASCII("Default/GCM Store");
  ASSERT_TRUE(base::CreateDirectory(path));
  leveldb::Options options;
  options.create_if_missing = true;
  leveldb::DB* raw = nullptr;
  ASSERT_TRUE(leveldb::DB::Open(options, path.value(), &raw).ok());
  std::unique_ptr<leveldb::DB> db(raw);
  ASSERT_TRUE(db->Put({}, "device_token_key", Encrypt("1234567")).ok());
  ASSERT_TRUE(db->Put({}, "device_aid_key", "cm1-plain-id").ok());
  db.reset();
  EXPECT_TRUE(LegacyProfile(Root()));
  Result result;
  ASSERT_TRUE(RewriteFiles(Root(), "a", "b", *old_, *target_, result));
  ASSERT_TRUE(leveldb::DB::Open(options, path.value(), &raw).ok());
  db.reset(raw);
  std::string value, plain;
  ASSERT_TRUE(db->Get({}, "device_token_key", &value).ok());
  EXPECT_TRUE(target_->DecryptString(value, &plain));
  EXPECT_EQ(plain, "1234567");
  ASSERT_TRUE(db->Get({}, "device_aid_key", &value).ok());
  EXPECT_EQ(value, "cm1-plain-id");
}

TEST_F(CmProfileCrypto, LeavesWebsiteAndExtensionFilesWithStoreNamesUntouched) {
  const std::string data = "cm1" + std::string(90, 'x');
  std::vector<base::FilePath> files;
  for (const char* name : {
      "Default/File System/001/Preferences",
      "Default/IndexedDB/owned.indexeddb.blob/Cookies",
      "Default/Extensions/owned/1.0/Login Data",
      "Default/Service Worker/CacheStorage/owned/Sessions_Encrypted/Session_1",
      "Default/Storage/ext/owned/def/IndexedDB/Preferences"}) {
    files.push_back(Write(name, data));
  }
  EXPECT_TRUE(LegacyProfile(Root()));
  Result result;
  ASSERT_TRUE(RewriteFiles(Root(), "a", "b", *old_, *target_, result));
  ASSERT_TRUE(RebindPreferences(Root(), "a", "b", *target_, result));
  for (const auto& path : files) {
    EXPECT_EQ(Classify(Root(), path), StorePath::kOpaque);
    EXPECT_EQ(Read(path, kMaxFile), data);
  }
  EXPECT_EQ(result.values, 0u);
}

TEST_F(CmProfileCrypto, IgnoresOnlyExactRootSingletonArtifactsBeforeProfileLoad) {
  for (const char* name : {"SingletonLock", "SingletonCookie", "SingletonSocket"}) {
    ASSERT_TRUE(base::CreateSymbolicLink(Root().AppendASCII("not-followed"), Root().AppendASCII(name)));
  }
  ASSERT_TRUE(base::CreateDirectory(Root().AppendASCII("tmp")));
  EXPECT_TRUE(EmptyProfile(Root()));
  Write("cm-diagnostic-stderr.log", "own diagnostic");
  EXPECT_TRUE(EmptyProfile(Root()));
  ASSERT_TRUE(base::CreateSymbolicLink(Root().AppendASCII("not-followed"), Root().AppendASCII("other")));
  EXPECT_FALSE(EmptyProfile(Root()));
}
}  // namespace
}  // namespace cm_browser::profile_crypto
