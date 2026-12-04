// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "chrome/common/cm_profile_crypto_paths.h"

#include <algorithm>
#include <string_view>

#include "base/strings/string_util.h"

namespace cm_browser::profile_crypto {
namespace {
bool Profile(std::string_view name) {
  return name == "Default" || name == "System Profile" || name == "Guest Profile" ||
      (name.starts_with("Profile ") && name.size() > 8 &&
      std::ranges::all_of(name.substr(8), [](char c) { return base::IsAsciiDigit(c); }));
}
bool Database(std::string_view name) {
  return name == "Cookies" || name == "Extension Cookies" || name == "Login Data" ||
         name == "Login Data For Account" || name == "Account Login Data" ||
         name == "Web Data" || name == "Account Web Data" ||
         name == "HistoryEmbeddings" || name == "annotated_page_contents_db";
}
bool Cipher(std::string_view name) {
  return name == "EncryptedBookmarks2" || name == "EncryptedAccountBookmarks2" ||
         name == "EncryptedBookmarks" || name == "EncryptedAccountBookmarks" ||
         name == "EncryptedBookmarks2.bak" || name == "EncryptedAccountBookmarks2.bak" ||
         name == "local_domains_data.pb";
}
StorePath Network(std::string_view name) {
  if (name == "Cookies") { return StorePath::kDatabase; }
  if (name == "Device Bound Sessions") { return StorePath::kDeviceSessions; }
  return StorePath::kOpaque;
}
}  // namespace

StorePath Classify(const base::FilePath& root, const base::FilePath& file) {
  base::FilePath relative;
  if (!root.AppendRelativePath(file, &relative)) { return StorePath::kOpaque; }
  auto parts = relative.GetComponents();
  if (parts.size() == 1 && parts[0] == "Local State") { return StorePath::kPreferences; }
  if (parts.size() < 2 || !Profile(parts[0])) { return StorePath::kOpaque; }
  const auto& name = parts.back();
  if (parts.size() == 2) {
    if (name == "Preferences" || name == "Secure Preferences") { return StorePath::kPreferences; }
    if (Database(name)) { return StorePath::kDatabase; }
    if (Cipher(name)) { return StorePath::kCipherFile; }
    if (name == "passkey_enclave_state") { return StorePath::kEnclave; }
    return Network(name);
  }
  if (parts.size() == 3) {
    if (parts[1] == "Network") { return Network(name); }
    if (parts[1] == "Sessions" || parts[1] == "Sessions_Encrypted") { return StorePath::kSessions; }
    if (parts[1] == "Sync Data" && name == "Nigori.bin") { return StorePath::kCipherFile; }
    if (parts[1] == "GCM Store" && name == "CURRENT") { return StorePath::kLevelDbCurrent; }
  }
  if (parts.size() == 4 && parts[1] == "Sync Data" && parts[2] == "LevelDB" && name == "CURRENT") {
    return StorePath::kLevelDbCurrent;
  }
  if ((parts.size() == 6 || parts.size() == 7) && parts[1] == "Storage" && parts[2] == "ext" &&
      !parts[3].empty() && (parts[4] == "def" ||
      (parts[4].size() == 12 && std::ranges::all_of(parts[4], [](char c) { return base::IsHexDigit(c); })))) {
    if (parts.size() == 6 || parts[5] == "Network") { return Network(name); }
  }
  return StorePath::kOpaque;
}
}  // namespace cm_browser::profile_crypto
