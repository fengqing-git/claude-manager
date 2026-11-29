// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "chrome/common/cm_profile_crypto_guard.h"

#include <algorithm>
#include <string_view>

#include "base/files/file_enumerator.h"
#include "base/files/file_util.h"
#include "base/json/json_reader.h"
#include "base/numerics/byte_conversions.h"
#include "base/strings/string_util.h"
#include "chrome/common/cm_profile_crypto_files.h"
#include "chrome/common/cm_profile_crypto_guard_leveldb.h"
#include "chrome/common/cm_profile_crypto_io.h"
#include "chrome/common/cm_profile_crypto_paths.h"
#include "chrome/common/cm_profile_crypto_prefs.h"
#include "chrome/common/cm_profile_crypto_sql.h"

namespace cm_browser::profile_crypto {
namespace {
bool Profile(std::string_view name) {
  return name == "Default" || name == "System Profile" || name == "Guest Profile" ||
      (name.starts_with("Profile ") && name.size() > 8 &&
       std::ranges::all_of(name.substr(8), [](char c) { return base::IsAsciiDigit(c); }));
}

bool NativeDirectory(const base::FilePath& root, const base::FilePath& path) {
  base::FilePath relative;
  if (!root.AppendRelativePath(path, &relative)) { return false; }
  auto parts = relative.GetComponents();
  if (!Profile(parts[0])) { return false; }
  if (parts.size() == 1) { return true; }
  if (parts.size() == 2) {
    return parts[1] == "Network" || parts[1] == "Sessions" ||
        parts[1] == "Sessions_Encrypted" || parts[1] == "Sync Data" ||
        parts[1] == "GCM Store" || parts[1] == "Storage";
  }
  if (parts.size() == 3 && parts[1] == "Sync Data") { return parts[2] == "LevelDB"; }
  if (parts.size() >= 3 && parts[1] == "Storage" && parts[2] == "ext") {
    if (parts.size() <= 4) { return true; }
    const bool partition = parts[4] == "def" || (parts[4].size() == 12 &&
        std::ranges::all_of(parts[4], [](char c) { return base::IsHexDigit(c); }));
    return partition && (parts.size() == 5 || (parts.size() == 6 && parts[5] == "Network"));
  }
  return false;
}

bool LegacyFile(const base::FilePath& path, StorePath kind) {
  if (kind == StorePath::kDatabase) { return LegacyDatabase(path); }
  if (kind == StorePath::kDeviceSessions || kind == StorePath::kLevelDbCurrent) {
    return SafeFile(path);
  }
  auto text = Read(path, kMaxFile);
  if (!text) { return false; }
  if (kind == StorePath::kPreferences) {
    auto value = base::JSONReader::Read(*text, base::JSON_PARSE_RFC, 64);
    return value && !HasAccountPreferenceData(*value);
  }
  if (kind == StorePath::kCipherFile || kind == StorePath::kEnclave) {
    return !text->starts_with("cm1");
  }
  if (kind != StorePath::kSessions || text->size() < 8 || !text->starts_with("SNSS")) {
    return false;
  }
  const uint32_t version = base::U32FromNativeEndian(base::as_byte_span(*text).subspan<4u, 4u>());
  if (version == 3) { return true; }
  if (version != 5) { return false; }
  for (size_t offset = 8; offset < text->size();) {
    if (text->size() - offset < 4) { return false; }
    const uint32_t size = base::U32FromNativeEndian(base::as_byte_span(*text).subspan(offset).first<4u>());
    offset += 4;
    if (!size || size > kMaxValue || size > text->size() - offset ||
        (size >= 3 && text->compare(offset, 3, "cm1") == 0)) { return false; }
    offset += size;
  }
  return true;
}

bool Scan(const base::FilePath& root, const base::FilePath& directory, size_t& count) {
  if (!SafeRoot(directory)) { return false; }
  const auto name = directory.BaseName().value();
  if (name == "GCM Store" || (name == "LevelDB" && directory.DirName().BaseName().value() == "Sync Data")) {
    return LegacyLevelDatabase(directory);
  }
  base::FileEnumerator walk(directory, false, base::FileEnumerator::FILES |
      base::FileEnumerator::DIRECTORIES | base::FileEnumerator::SHOW_SYM_LINKS);
  for (auto path = walk.Next(); !path.empty(); path = walk.Next()) {
    if (NativeDirectory(root, path)) {
      if (++count > 100000 || !Scan(root, path, count)) { return false; }
      continue;
    }
    const auto kind = Classify(root, path);
    if (kind != StorePath::kOpaque && (++count > 100000 || !LegacyFile(path, kind))) {
      return false;
    }
  }
  return walk.GetError() == base::File::FILE_OK;
}
}  // namespace

bool LegacyProfile(const base::FilePath& root) {
  size_t count = 0;
  return Scan(root, root, count);
}
}  // namespace cm_browser::profile_crypto
