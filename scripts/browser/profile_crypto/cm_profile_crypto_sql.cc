// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "chrome/common/cm_profile_crypto_sql.h"

#include <algorithm>
#include <memory>
#include <string_view>
#include <vector>

#include "base/containers/span.h"
#include "base/strings/string_number_conversions.h"
#include "base/strings/string_util.h"
#include "base/strings/string_view_util.h"
#include "chrome/common/cm_profile_crypto_io.h"
#include "chrome/common/cm_profile_crypto_readonly_sql.h"
#include "crypto/hash.h"
#include "crypto/secure_util.h"
#include "third_party/sqlite/sqlite3.h"

namespace cm_browser::profile_crypto {
namespace {
using Database = std::unique_ptr<sqlite3, decltype(&sqlite3_close)>;
using Statement = std::unique_ptr<sqlite3_stmt, decltype(&sqlite3_finalize)>;

bool Initialized() {
  static const bool initialized = sqlite3_initialize() == SQLITE_OK;
  return initialized;
}

Statement Prepare(sqlite3* db, const std::string& sql) {
  sqlite3_stmt* statement = nullptr;
  if (sqlite3_prepare_v2(db, sql.c_str(), -1, &statement, nullptr) != SQLITE_OK) {
    return {nullptr, sqlite3_finalize};
  }
  return {statement, sqlite3_finalize};
}
bool Execute(sqlite3* db, const char* sql) {
  return sqlite3_exec(db, sql, nullptr, nullptr, nullptr) == SQLITE_OK;
}
bool Identifier(std::string_view name) {
  return !name.empty() && name.size() < 128 && std::ranges::all_of(name, [](char c) {
    return base::IsAsciiAlpha(c) || base::IsAsciiDigit(c) || c == '_';
  });
}
std::string Column(sqlite3_stmt* s, int index) {
  auto* data = static_cast<const char*>(sqlite3_column_blob(s, index));
  int size = sqlite3_column_bytes(s, index);
  return data && size > 0 ? std::string(data, static_cast<size_t>(size)) : std::string();
}
std::string Store(std::string_view name) {
  if (name == "Cookies" || name == "Extension Cookies") { return "cookies"; }
  if (name == "Login Data" || name == "Login Data For Account" ||
      name == "Account Login Data") { return "passwords"; }
  if (name == "Web Data" || name == "Account Web Data") { return "web_data"; }
  if (name == "HistoryEmbeddings") { return "history_embeddings"; }
  if (name == "annotated_page_contents_db") { return "page_content"; }
  return "other_database";
}
bool EncryptedField(std::string_view store, std::string_view table,
                    std::string_view column) {
  if (store == "passwords") {
    return (table == "logins" && column == "password_value") ||
           (table == "password_notes" && column == "value") ||
           (table == "sync_entities_metadata" && column == "metadata");
  }
  if (store == "web_data") {
    return (table == "token_service" && column == "encrypted_token") ||
        (table == "keywords" && column == "url_hash") ||
        (table == "credit_cards" && column == "card_number_encrypted") ||
        ((table == "local_ibans" || table == "local_stored_cvc" ||
          table == "server_stored_cvc" || table == "autofill_ai_attributes") &&
         column == "value_encrypted") ||
        ((table == "generic_payment_instruments" ||
          table == "payment_instrument_creation_options") &&
         column == "serialized_value_encrypted");
  }
  return (table == "passages" && column == "passages_blob") ||
         (table == "page_content" && column == "value");
}
bool Bind(sqlite3_stmt* statement, int type, const std::string& value) {
  if (type == SQLITE_TEXT) {
    return sqlite3_bind_text(statement, 1, value.data(), static_cast<int>(value.size()),
                             SQLITE_TRANSIENT) == SQLITE_OK;
  }
  return sqlite3_bind_blob(statement, 1, value.data(), static_cast<int>(value.size()),
                           SQLITE_TRANSIENT) == SQLITE_OK;
}
bool HasColumn(sqlite3* db, const std::string& table, const char* column) {
  auto info = Prepare(db, "SELECT 1 FROM pragma_table_info('" + table + "') WHERE name=?");
  return info && sqlite3_bind_text(info.get(), 1, column, -1, SQLITE_STATIC) == SQLITE_OK &&
         sqlite3_step(info.get()) == SQLITE_ROW;
}

// Rows bound to this device's keys cannot work elsewhere; the copy drops them.
bool DropDeviceBoundRows(sqlite3* db, const std::string& store, const std::string& table,
                         Result& result) {
  const char* kind = nullptr;
  std::string sql;
  if (store == "web_data" && table == "token_service" && HasColumn(db, table, "binding_key")) {
    kind = "chrome_sign_in";
    sql = "DELETE FROM token_service WHERE length(binding_key) > 0";
  } else if (table == "device_bound_sessions") {
    kind = "device_session";
    sql = "DELETE FROM device_bound_sessions";
  } else {
    return true;
  }
  if (!Execute(db, sql.c_str())) { return result.Fail("database_write_failed"); }
  if (sqlite3_changes(db) > 0) { result.LeaveOut(kind); }
  return true;
}

bool RewriteTable(sqlite3* db, const std::string& store, const std::string& table,
                  const os_crypt_async::Encryptor& source,
                  const os_crypt_async::Encryptor& target, Result& result) {
  if (!DropDeviceBoundRows(db, store, table, result)) { return false; }
  auto rows = Prepare(db, "SELECT rowid,* FROM \"" + table + "\"");
  if (!rows) { return result.Fail("unsupported_database_table"); }
  const int columns = sqlite3_column_count(rows.get());
  uint64_t count = 0;
  int state;
  while ((state = sqlite3_step(rows.get())) == SQLITE_ROW) {
    if (++count > 10000000) { return result.Fail("database_limit"); }
    for (int col = 1; col < columns; ++col) {
      const std::string name(sqlite3_column_name(rows.get(), col));
      int type = sqlite3_column_type(rows.get(), col);
      if (type != SQLITE_BLOB && type != SQLITE_TEXT) { continue; }
      auto value = Column(rows.get(), col);
      if (value.empty()) { continue; }
      const bool supported = EncryptedField(store, table, name);
      if (!supported) {
        const bool shaped = (value.starts_with("cm1") && value.size() >= 31) ||
            (value.starts_with("v10") && value.size() >= 19 && (value.size() - 3) % 16 == 0);
        if ((type == SQLITE_BLOB && shaped) || name.find("encrypted") != std::string::npos) {
          return result.Fail("unsupported_encrypted_column");
        }
        if ((table == "token_service" && name == "binding_key") ||
            table == "device_bound_sessions") {
          return result.Fail("device_bound_data");
        }
        continue;
      }
      if (!Identifier(name)) { return result.Fail("database_identifier"); }
      auto encrypted = Reencrypt(value, source, target);
      if (!encrypted) { return result.Fail("decrypt_failed"); }
      auto update = Prepare(db, "UPDATE \"" + table + "\" SET \"" + name +
                               "\"=? WHERE rowid=?");
      if (!update || !Bind(update.get(), type, *encrypted) ||
          sqlite3_bind_int64(update.get(), 2, sqlite3_column_int64(rows.get(), 0)) != SQLITE_OK ||
          sqlite3_step(update.get()) != SQLITE_DONE || sqlite3_changes(db) != 1) {
        return result.Fail("database_write_failed");
      }
      result.Count(store);
    }
  }
  return state == SQLITE_DONE || result.Fail("database_read_failed");
}

bool RewriteCookies(sqlite3* db, const os_crypt_async::Encryptor& source,
                    const os_crypt_async::Encryptor& target, Result& result) {
  auto version = Prepare(db, "SELECT value FROM meta WHERE key='version'");
  if (!version || sqlite3_step(version.get()) != SQLITE_ROW) {
    return result.Fail("cookie_schema");
  }
  const int schema = sqlite3_column_int(version.get(), 0);
  if (schema < 20 || schema > 24) { return result.Fail("cookie_schema"); }
  auto rows = Prepare(db, "SELECT rowid,host_key,value,encrypted_value FROM cookies");
  if (!rows) { return result.Fail("cookie_schema"); }
  int state;
  uint64_t count = 0;
  std::vector<int64_t> device_bound;
  while ((state = sqlite3_step(rows.get())) == SQLITE_ROW) {
    if (++count > 10000000) { return result.Fail("database_limit"); }
    auto domain = Column(rows.get(), 1);
    auto clear = Column(rows.get(), 2);
    auto cipher = Column(rows.get(), 3);
    std::optional<std::string> plaintext;
    if (!cipher.empty()) {
      if (!clear.empty() || !Ciphertext(cipher) || cipher.size() > kMaxValue) {
        return result.Fail("cookie_invalid");
      }
      plaintext = source.DecryptData(base::as_byte_span(cipher));
    } else {
      plaintext = clear;
      if (schema >= 24) {
        auto hash = crypto::hash::Sha256(domain);
        plaintext->insert(0, base::as_string_view(hash));
      }
    }
    if (!plaintext) { return result.Fail("decrypt_failed"); }
    if (schema >= 24) {
      auto hash = crypto::hash::Sha256(domain);
      if (plaintext->size() < hash.size() || !crypto::SecureMemEqual(
              base::as_byte_span(*plaintext).first(hash.size()), hash)) {
        crypto::SecureZeroBuffer(base::as_writable_byte_span(*plaintext));
        return result.Fail("cookie_domain_hash");
      }
    }
    std::string encrypted;
    bool valid = target.EncryptString(*plaintext, &encrypted) && encrypted.starts_with("cm1");
    auto check = valid ? target.DecryptData(base::as_byte_span(encrypted)) : std::nullopt;
    valid = check && crypto::SecureMemEqual(base::as_byte_span(*plaintext), base::as_byte_span(*check));
    crypto::SecureZeroBuffer(base::as_writable_byte_span(*plaintext));
    if (check) { crypto::SecureZeroBuffer(base::as_writable_byte_span(*check)); }
    if (!valid) { return result.Fail("encrypt_failed"); }
    auto update = Prepare(db, "UPDATE cookies SET value='',encrypted_value=? WHERE rowid=?");
    if (!update || !Bind(update.get(), SQLITE_BLOB, encrypted) ||
        sqlite3_bind_int64(update.get(), 2, sqlite3_column_int64(rows.get(), 0)) != SQLITE_OK ||
        sqlite3_step(update.get()) != SQLITE_DONE || sqlite3_changes(db) != 1) {
      return result.Fail("database_write_failed");
    }
    result.Count("cookies");
  }
  if (state != SQLITE_DONE) { return result.Fail("database_read_failed"); }
  rows.reset();
  for (int64_t rowid : device_bound) {
    auto remove = Prepare(db, "DELETE FROM cookies WHERE rowid=?");
    if (!remove || sqlite3_bind_int64(remove.get(), 1, rowid) != SQLITE_OK ||
        sqlite3_step(remove.get()) != SQLITE_DONE || sqlite3_changes(db) != 1) {
      return result.Fail("database_write_failed");
    }
  }
  return true;
}
}  // namespace

bool LegacyDatabase(const base::FilePath& path) {
  if (!Initialized() || !SafeFile(path)) { return false; }
  return WithReadonlyDatabase(path, [&](sqlite3* db) {
    if (!Execute(db, "PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY")) { return false; }
    sqlite3_limit(db, SQLITE_LIMIT_LENGTH, static_cast<int>(kMaxValue));
    auto tables = Prepare(db, "SELECT name FROM sqlite_master WHERE type='table'");
    if (!tables) { return false; }
    int state;
    while ((state = sqlite3_step(tables.get())) == SQLITE_ROW) {
      auto name = Column(tables.get(), 0);
      if (name.starts_with("sqlite_")) { continue; }
      if (!Identifier(name)) { return false; }
      auto rows = Prepare(db, "SELECT * FROM \"" + name + "\"");
      if (!rows) { return false; }
      int row;
      const auto store = Store(path.BaseName().value());
      uint64_t count = 0;
      while ((row = sqlite3_step(rows.get())) == SQLITE_ROW) {
        if (++count > 10000000) { return false; }
        for (int col = 0; col < sqlite3_column_count(rows.get()); ++col) {
          const std::string column(sqlite3_column_name(rows.get(), col));
          if (EncryptedField(store, name, column) ||
              (store == "cookies" && name == "cookies" && column == "encrypted_value")) {
            const auto value = Column(rows.get(), col);
            if (value.starts_with("cm1")) { return false; }
          }
        }
      }
      if (row != SQLITE_DONE) { return false; }
    }
    return state == SQLITE_DONE;
  });
}

bool EmptyDeviceSessions(const base::FilePath& path) {
  if (!Initialized() || !SafeFile(path)) { return false; }
  sqlite3* raw = nullptr;
  int opened = sqlite3_open_v2(path.value().c_str(), &raw,
      SQLITE_OPEN_READONLY | SQLITE_OPEN_NOFOLLOW, nullptr);
  Database db(raw, sqlite3_close);
  if (opened != SQLITE_OK || !Execute(db.get(), "PRAGMA trusted_schema=OFF")) { return false; }
  auto schema = Prepare(db.get(), "SELECT sql FROM sqlite_master WHERE name='dbsc_session_tbl' AND type='table'");
  if (!schema || sqlite3_step(schema.get()) != SQLITE_ROW ||
      base::ToLowerASCII(Column(schema.get(), 0)).find("virtual table") != std::string::npos) { return false; }
  auto rows = Prepare(db.get(), "SELECT 1 FROM dbsc_session_tbl LIMIT 1");
  return rows && sqlite3_step(rows.get()) == SQLITE_DONE;
}

std::vector<std::string> DeviceSessionSites(const base::FilePath& path) {
  std::vector<std::string> sites;
  if (!Initialized() || !SafeFile(path)) { return sites; }
  sqlite3* raw = nullptr;
  int opened = sqlite3_open_v2(path.value().c_str(), &raw,
      SQLITE_OPEN_READONLY | SQLITE_OPEN_NOFOLLOW, nullptr);
  Database db(raw, sqlite3_close);
  if (opened != SQLITE_OK || !Execute(db.get(), "PRAGMA trusted_schema=OFF")) { return sites; }
  auto schema = Prepare(db.get(), "SELECT sql FROM sqlite_master WHERE name='dbsc_session_tbl' AND type='table'");
  if (!schema || sqlite3_step(schema.get()) != SQLITE_ROW ||
      base::ToLowerASCII(Column(schema.get(), 0)).find("virtual table") != std::string::npos) {
    return sites;
  }
  auto rows = Prepare(db.get(), "SELECT key FROM dbsc_session_tbl LIMIT " +
                                    base::NumberToString(kMaxLeftOutSites));
  while (rows && sqlite3_step(rows.get()) == SQLITE_ROW) {
    sites.push_back(Column(rows.get(), 0));
  }
  return sites;
}

bool RewriteDatabase(const base::FilePath& path,
                     const os_crypt_async::Encryptor& source,
                     const os_crypt_async::Encryptor& target, Result& result) {
  if (!Initialized() || !SafeFile(path)) { return result.Fail("unsafe_database"); }
  sqlite3* raw = nullptr;
  int opened = sqlite3_open_v2(path.value().c_str(), &raw,
      SQLITE_OPEN_READWRITE | SQLITE_OPEN_NOFOLLOW | SQLITE_OPEN_PRIVATECACHE, nullptr);
  Database db(raw, sqlite3_close);
  if (opened != SQLITE_OK) { return result.Fail("database_open_failed"); }
  sqlite3_limit(db.get(), SQLITE_LIMIT_LENGTH, static_cast<int>(kMaxValue));
  sqlite3_db_config(db.get(), SQLITE_DBCONFIG_DEFENSIVE, 1, nullptr);
  if (!Execute(db.get(), "PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY; BEGIN IMMEDIATE")) {
    return result.Fail("database_busy");
  }
  auto schema = Prepare(db.get(), "SELECT type,name,sql FROM sqlite_master WHERE type IN ('table','trigger','view')");
  if (!schema) { return result.Fail("database_schema"); }
  std::vector<std::string> tables;
  int state;
  while ((state = sqlite3_step(schema.get())) == SQLITE_ROW) {
    auto type = Column(schema.get(), 0);
    auto name = Column(schema.get(), 1);
    auto sql = Column(schema.get(), 2);
    if (name.starts_with("sqlite_")) { continue; }
    if (type != "table" || !Identifier(name) ||
        base::ToLowerASCII(sql).find("virtual table") != std::string::npos ||
        base::ToLowerASCII(sql).find("without rowid") != std::string::npos) {
      return result.Fail("unsupported_database_schema");
    }
    if (tables.size() >= 1024) { return result.Fail("database_limit"); }
    tables.push_back(std::move(name));
  }
  schema.reset();
  if (state != SQLITE_DONE) { return result.Fail("database_schema"); }
  const auto store = Store(path.BaseName().value());
  int maximum = store == "passwords" ? 43 : store == "web_data" ? 158 : 1;
  if (store != "cookies" && store != "page_content") {
    auto version = Prepare(db.get(), "SELECT value FROM meta WHERE key='version'");
    if (!version || sqlite3_step(version.get()) != SQLITE_ROW ||
        sqlite3_column_int(version.get(), 0) < 1 ||
        sqlite3_column_int(version.get(), 0) > maximum) {
      return result.Fail("database_version_unsupported");
    }
  }
  for (const auto& table : tables) {
    if (store == "cookies" && table == "cookies") {
      if (!RewriteCookies(db.get(), source, target, result)) { return false; }
    } else if (!RewriteTable(db.get(), store, table, source, target, result)) {
      return false;
    }
  }
  if (!Execute(db.get(), "COMMIT; PRAGMA wal_checkpoint(TRUNCATE)") || !SafeFile(path)) {
    return result.Fail("database_commit_failed");
  }
  return true;
}
}  // namespace cm_browser::profile_crypto
