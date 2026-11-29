// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "chrome/common/cm_profile_crypto_readonly_sql.h"

#include <sys/stat.h>

#include <array>
#include <memory>
#include <optional>
#include <string>
#include <vector>

#include "base/containers/span.h"
#include "base/files/file_util.h"
#include "base/files/scoped_temp_dir.h"
#include "base/strings/escape.h"
#include "chrome/common/cm_profile_crypto_io.h"
#include "crypto/hash.h"
#include "crypto/secure_util.h"
#include "third_party/sqlite/sqlite3.h"

namespace cm_browser::profile_crypto {
namespace {
bool Same(const struct stat& a, const struct stat& b) {
  return a.st_dev == b.st_dev && a.st_ino == b.st_ino && a.st_size == b.st_size &&
      a.st_mtimespec.tv_sec == b.st_mtimespec.tv_sec &&
      a.st_mtimespec.tv_nsec == b.st_mtimespec.tv_nsec &&
      a.st_ctimespec.tv_sec == b.st_ctimespec.tv_sec &&
      a.st_ctimespec.tv_nsec == b.st_ctimespec.tv_nsec;
}

struct Snapshot {
  base::FilePath path;
  struct stat identity;
  std::array<uint8_t, 32> hash;
  std::string bytes;
  ~Snapshot() { crypto::SecureZeroBuffer(base::as_writable_byte_span(bytes)); }
  bool Unchanged() const {
    struct stat current;
    if (lstat(path.value().c_str(), &current) || !Same(identity, current)) { return false; }
    auto value = Read(path, kMaxFile);
    if (!value) { return false; }
    const bool valid = crypto::hash::Sha256(*value) == hash;
    crypto::SecureZeroBuffer(base::as_writable_byte_span(*value));
    return valid;
  }
};

std::unique_ptr<Snapshot> Capture(const base::FilePath& path) {
  auto value = std::make_unique<Snapshot>();
  value->path = path;
  if (lstat(path.value().c_str(), &value->identity)) { return nullptr; }
  auto bytes = Read(path, kMaxFile);
  struct stat after;
  if (!bytes || lstat(path.value().c_str(), &after) || !Same(value->identity, after)) { return nullptr; }
  value->bytes = std::move(*bytes);
  value->hash = crypto::hash::Sha256(value->bytes);
  return value;
}
}  // namespace

bool WithReadonlyDatabase(const base::FilePath& path,
                          base::FunctionRef<bool(sqlite3*)> inspect) {
  auto main = Capture(path);
  if (!main) { return false; }
  const auto journal_path = base::FilePath(path.value() + "-journal");
  struct stat journal_info;
  if (!lstat(journal_path.value().c_str(), &journal_info)) {
    if (!SafeFile(journal_path) || journal_info.st_size) { return false; }
  } else if (errno != ENOENT) { return false; }
  const auto wal_path = base::FilePath(path.value() + "-wal");
  struct stat wal_info;
  const bool wal_exists = !lstat(wal_path.value().c_str(), &wal_info);
  if (!wal_exists && errno != ENOENT) { return false; }
  auto wal = wal_exists ? Capture(wal_path) : nullptr;
  if (wal_exists && !wal) { return false; }

  base::ScopedTempDir temporary;
  std::string open_path;
  int flags = SQLITE_OPEN_READONLY | SQLITE_OPEN_NOFOLLOW | SQLITE_OPEN_PRIVATECACHE;
  if (wal && !wal->bytes.empty()) {
    if (!temporary.CreateUniqueTempDir()) { return false; }
    auto private_root = base::MakeAbsoluteFilePath(temporary.GetPath());
    if (!base::SetPosixFilePermissions(private_root, 0700) || !SafeRoot(private_root)) { return false; }
    auto copy = private_root.AppendASCII("database");
    if (!Replace(copy, main->bytes) || !Replace(base::FilePath(copy.value() + "-wal"), wal->bytes)) {
      return false;
    }
    flags = SQLITE_OPEN_READWRITE | SQLITE_OPEN_NOFOLLOW | SQLITE_OPEN_PRIVATECACHE;
    open_path = copy.value();
  } else {
    open_path = "file:" + base::EscapePath(path.value()) + "?immutable=1";
    flags |= SQLITE_OPEN_URI;
  }
  crypto::SecureZeroBuffer(base::as_writable_byte_span(main->bytes));
  main->bytes.clear();
  if (wal) {
    crypto::SecureZeroBuffer(base::as_writable_byte_span(wal->bytes));
    wal->bytes.clear();
  }
  sqlite3* raw = nullptr;
  const int opened = sqlite3_open_v2(open_path.c_str(), &raw, flags, nullptr);
  std::unique_ptr<sqlite3, decltype(&sqlite3_close)> db(raw, sqlite3_close);
  const bool valid = opened == SQLITE_OK &&
      sqlite3_exec(db.get(), "PRAGMA query_only=ON", nullptr, nullptr, nullptr) == SQLITE_OK &&
      inspect(db.get());
  db.reset();
  const bool wal_unchanged = wal ? wal->Unchanged() :
      lstat(wal_path.value().c_str(), &wal_info) && errno == ENOENT;
  return valid && main->Unchanged() && wal_unchanged;
}
}  // namespace cm_browser::profile_crypto
