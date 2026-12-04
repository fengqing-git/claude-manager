// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "chrome/common/cm_profile_crypto_files.h"

#include <algorithm>
#include <cstring>
#include <limits>

#include "base/files/file.h"
#include "base/files/file_util.h"
#include "base/base64.h"
#include "base/json/json_reader.h"
#include "base/json/json_writer.h"
#include "base/numerics/byte_conversions.h"
#include "base/strings/string_view_util.h"
#include "chrome/common/cm_profile_crypto_io.h"
#include "chrome/common/cm_profile_crypto_leveldb.h"
#include "chrome/common/cm_profile_crypto_prefs.h"
#include "chrome/common/cm_profile_crypto_paths.h"
#include "chrome/common/cm_profile_crypto_sql.h"

namespace cm_browser::profile_crypto {
namespace {
bool RewritePrefs(const base::FilePath& path, const std::string& old_device,
                  const std::string& new_device,
                  const os_crypt_async::Encryptor& source,
                  const os_crypt_async::Encryptor& target, Result& result) {
  auto text = Read(path, kMaxFile);
  auto dict = text ? base::JSONReader::ReadDict(*text, base::JSON_PARSE_RFC, 64) : std::nullopt;
  if (!dict) { return result.Fail("preferences_invalid"); }
  if (!RewritePreferences(*dict, old_device, new_device, source, target, result)) { return false; }
  auto serialized = base::WriteJson(*dict);
  return (serialized && Replace(path, *serialized)) || result.Fail("preferences_write_failed");
}

bool RewriteSession(const base::FilePath& path,
                    const os_crypt_async::Encryptor& source,
                    const os_crypt_async::Encryptor& target, Result& result) {
  auto bytes = Read(path, kMaxFile);
  if (!bytes || bytes->size() < 8) { return result.Fail("session_invalid"); }
  const uint32_t version = base::U32FromNativeEndian(base::as_byte_span(*bytes).subspan<4u, 4u>());
  if (bytes->compare(0, 4, "SNSS") != 0) { return result.Fail("session_invalid"); }
  if (version == 3) { return true; }
  if (version != 5) { return result.Fail("session_format_unsupported"); }
  std::string output = bytes->substr(0, 8);
  size_t offset = 8;
  while (offset < bytes->size()) {
    if (bytes->size() - offset < 4) { return result.Fail("session_truncated"); }
    const uint32_t size = base::U32FromNativeEndian(base::as_byte_span(*bytes).subspan(offset).first<4u>());
    offset += 4;
    if (!size || size > kMaxValue || size > bytes->size() - offset) {
      return result.Fail("session_truncated");
    }
    auto encrypted = Reencrypt(std::string_view(*bytes).substr(offset, size), source, target);
    if (!encrypted || encrypted->size() > std::numeric_limits<uint32_t>::max()) {
      return result.Fail("session_decrypt_failed");
    }
    uint32_t new_size = static_cast<uint32_t>(encrypted->size());
    output.append(base::as_string_view(base::U32ToNativeEndian(new_size)));
    output.append(*encrypted);
    offset += size;
    if (output.size() > kMaxFile) { return result.Fail("session_limit"); }
    result.Count("sessions");
  }
  return Replace(path, output) || result.Fail("session_write_failed");
}

// The store and any SQLite side files go: a journal left without its database would be
// replayed into the empty store Chromium creates.
bool Remove(const base::FilePath& path) {
  bool removed = base::DeleteFile(path);
  for (const char* suffix : {"-journal", "-wal", "-shm"}) {
    removed = base::DeleteFile(base::FilePath::FromUTF8Unsafe(path.AsUTF8Unsafe() + suffix)) &&
              removed;
  }
  return removed;
}

std::optional<std::string> Header(const base::FilePath& path) {
  base::File file(path, base::File::FLAG_OPEN | base::File::FLAG_READ | base::File::FLAG_NO_FOLLOW);
  if (!file.IsValid()) { return std::nullopt; }
  std::array<char, 16> bytes{};
  auto length = file.ReadAtCurrentPos(base::as_writable_byte_span(bytes));
  if (!length) { return std::nullopt; }
  return std::string(base::as_string_view(base::span(bytes).first(*length)));
}

}  // namespace

bool RewriteFiles(const base::FilePath& root, const std::string& old_device,
                  const std::string& new_device,
                  const os_crypt_async::Encryptor& source,
                  const os_crypt_async::Encryptor& target, Result& result) {
  auto files = Files(root);
  if (!files) { return result.Fail("unsafe_profile"); }
  std::vector<base::FilePath> sync_databases;
  for (const auto& path : *files) {
    const std::string name = path.BaseName().value();
    const auto kind = Classify(root, path);
    if (kind == StorePath::kOpaque) { continue; }
    if (kind == StorePath::kLevelDbCurrent) {
      sync_databases.push_back(path.DirName());
      continue;
    }
    auto header = Header(path);
    if (!header) { return result.Fail("profile_read_failed"); }
    if (kind == StorePath::kDeviceSessions) {
      if (!EmptyDeviceSessions(path)) {
        auto sites = DeviceSessionSites(path);
        if (!Remove(path)) { return result.Fail("device_bound_remove_failed"); }
        result.LeaveOut("device_session");
        for (const auto& site : sites) { result.LeaveOut("device_session", site); }
      }
    } else if (kind == StorePath::kEnclave) {
      if (!header->empty()) {
        if (!Remove(path)) { return result.Fail("device_bound_remove_failed"); }
        result.LeaveOut("passkeys");
      }
    } else if (kind == StorePath::kPreferences) {
      if (!RewritePrefs(path, old_device, new_device, source, target, result)) { return false; }
    } else if (kind == StorePath::kDatabase) {
      if (!header->starts_with("SQLite format 3") ||
          !RewriteDatabase(path, source, target, result)) { return false; }
    } else if (kind == StorePath::kCipherFile) {
      auto bytes = Read(path, kMaxFile);
      auto rewritten = bytes ? Reencrypt(*bytes, source, target) : std::nullopt;
      if (!rewritten || !Replace(path, *rewritten)) { return result.Fail("file_decrypt_failed"); }
      result.Count(name == "Nigori.bin" ? "sync_nigori"
                   : name == "local_domains_data.pb" ? "trusted_vault" : "bookmarks");
    } else if (kind == StorePath::kSessions) {
      if (!RewriteSession(path, source, target, result)) { return false; }
    }
  }
  for (const auto& path : sync_databases) {
    if (!RewriteSyncDatabase(path, &source, &target, result)) { return false; }
  }
  return true;
}

bool RebindPreferences(const base::FilePath& root, const std::string& old_device,
                       const std::string& new_device,
                       const os_crypt_async::Encryptor& encryptor, Result& result) {
  auto files = Files(root);
  if (!files) { return result.Fail("unsafe_profile"); }
  for (const auto& path : *files) {
    if (Classify(root, path) == StorePath::kPreferences &&
        !RewritePrefs(path, old_device, new_device, encryptor, encryptor, result)) { return false; }
  }
  return true;
}
}  // namespace cm_browser::profile_crypto
