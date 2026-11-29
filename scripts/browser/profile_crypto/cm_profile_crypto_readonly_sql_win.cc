// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "chrome/common/cm_profile_crypto_readonly_sql.h"

#include <algorithm>
#include <array>
#include <memory>
#include <string>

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
struct Snapshot {
  base::FilePath path;
  std::array<uint8_t, 32> hash;
  std::string bytes;
  ~Snapshot() { crypto::SecureZeroBuffer(base::as_writable_byte_span(bytes)); }
  bool Unchanged() const {
    auto now = Read(path, kMaxFile);
    if (!now) { return false; }
    const bool same = crypto::hash::Sha256(*now) == hash;
    crypto::SecureZeroBuffer(base::as_writable_byte_span(*now));
    return same;
  }
};

std::unique_ptr<Snapshot> Capture(const base::FilePath& path) {
  auto text = Read(path, kMaxFile);
  if (!text) { return nullptr; }
  auto result = std::make_unique<Snapshot>();
  result->path = path;
  result->bytes = std::move(*text);
  result->hash = crypto::hash::Sha256(result->bytes);
  return result;
}

base::FilePath WithSuffix(const base::FilePath& path, const wchar_t* suffix) {
  return base::FilePath(path.value() + suffix);
}

std::string ImmutableUri(const base::FilePath& path) {
  std::string name = path.AsUTF8Unsafe();
  std::replace(name.begin(), name.end(), '\\', '/');
  return "file:///" + base::EscapePath(name) + "?immutable=1";
}
}  // namespace

bool WithReadonlyDatabase(const base::FilePath& path,
                          base::FunctionRef<bool(sqlite3*)> inspect) {
  auto main = Capture(path);
  if (!main) { return false; }
  const auto journal = WithSuffix(path, L"-journal");
  if (base::PathExists(journal) || base::IsLink(journal)) {
    auto data = Read(journal, 1);
    if (!data || !data->empty()) { return false; }
  }
  const auto wal_file = WithSuffix(path, L"-wal");
  const bool wal_exists = base::PathExists(wal_file) || base::IsLink(wal_file);
  auto wal = wal_exists ? Capture(wal_file) : nullptr;
  if (wal_exists && !wal) { return false; }

  base::ScopedTempDir temporary;
  std::string open_path;
  int flags = SQLITE_OPEN_READONLY | SQLITE_OPEN_NOFOLLOW | SQLITE_OPEN_PRIVATECACHE;
  if (wal && !wal->bytes.empty()) {
    // Beside the database: the profile is verified private, and %TEMP% may not be.
    if (!temporary.CreateUniqueTempDirUnderPath(path.DirName())) { return false; }
    const auto copy = temporary.GetPath().AppendASCII("database");
    if (!Replace(copy, main->bytes) || !Replace(WithSuffix(copy, L"-wal"), wal->bytes)) {
      return false;
    }
    flags = SQLITE_OPEN_READWRITE | SQLITE_OPEN_NOFOLLOW | SQLITE_OPEN_PRIVATECACHE;
    open_path = copy.AsUTF8Unsafe();
  } else {
    open_path = ImmutableUri(path);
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
  return valid && main->Unchanged() &&
      (wal ? wal->Unchanged() : !base::PathExists(wal_file) && !base::IsLink(wal_file));
}
}  // namespace cm_browser::profile_crypto
