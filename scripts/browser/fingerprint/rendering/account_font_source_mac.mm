// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "third_party/blink/renderer/platform/fonts/mac/account_font_source_mac.h"

#include <sys/stat.h>
#include <unistd.h>

#include <optional>
#include <string>
#include <string_view>

#include "base/apple/scoped_cftyperef.h"
#include "base/files/file_path.h"
#include "base/files/file_util.h"
#include "base/strings/sys_string_conversions.h"
#include "third_party/blink/renderer/platform/account_fingerprint.h"
#include "third_party/blink/renderer/platform/fonts/account_font_policy.h"

namespace blink {

namespace {

bool ProtectedFontPath(const std::string& path) {
  constexpr std::string_view kAssetPrefix =
      "/System/Library/AssetsV2/com_apple_MobileAsset_Font";
  std::string asset_directory;
  std::optional<uid_t> asset_owner;
  if (path.starts_with(kAssetPrefix)) {
    const size_t root_end = path.find('/', kAssetPrefix.size());
    asset_directory = path.substr(0, path.find('/', root_end + 1));
    struct stat asset;
    if (lstat(asset_directory.c_str(), &asset) != 0 ||
        !S_ISDIR(asset.st_mode) || asset.st_uid == geteuid() ||
        (asset.st_mode & 0022) != 0) {
      return false;
    }
    asset_owner = asset.st_uid;
  }
  const auto permitted_owner = [&asset_directory, asset_owner](
                                   const std::string& name, uid_t owner) {
    if (asset_owner &&
        (name == asset_directory || name.starts_with(asset_directory + "/"))) {
      return owner == *asset_owner;
    }
    return owner == 0;
  };

  struct stat info;
  if (lstat(path.c_str(), &info) != 0 || !S_ISREG(info.st_mode) ||
      !permitted_owner(path, info.st_uid) || (info.st_mode & 0022) != 0) {
    return false;
  }
  size_t separator = path.find_last_of('/');
  while (separator != std::string::npos && separator != 0) {
    const std::string parent = path.substr(0, separator);
    if (lstat(parent.c_str(), &info) != 0 || !S_ISDIR(info.st_mode) ||
        !permitted_owner(parent, info.st_uid) || (info.st_mode & 0022) != 0) {
      return false;
    }
    separator = parent.find_last_of('/');
  }
  return true;
}

}  // namespace

bool AccountTrustedSystemFont(CTFontRef font, bool allow_asset_fallback) {
  const auto* account = CurrentAccountFingerprintIfConfigured();
  if (!account) {
    return true;
  }
  if (!font) {
    return false;
  }
  base::apple::ScopedCFTypeRef<CFTypeRef> location(
      CTFontCopyAttribute(font, kCTFontURLAttribute));
  if (!location || CFGetTypeID(location.get()) != CFURLGetTypeID()) {
    return false;
  }
  base::apple::ScopedCFTypeRef<CFStringRef> path(CFURLCopyFileSystemPath(
      static_cast<CFURLRef>(location.get()), kCFURLPOSIXPathStyle));
  base::apple::ScopedCFTypeRef<CFStringRef> family(CTFontCopyFamilyName(font));
  if (!path || !family) {
    return false;
  }
  std::string filename = base::SysCFStringRefToUTF8(path.get());
  if (!AccountAllowsSystemFontPath(filename, allow_asset_fallback)) {
    return false;
  }
  if (filename == kAccountReservedCjkFontAlias) {
    const base::FilePath canonical =
        base::MakeAbsoluteFilePath(base::FilePath(filename));
    if (canonical.value() != kAccountReservedCjkFontPath) {
      return false;
    }
    filename = canonical.value();
  }
  return ProtectedFontPath(filename) &&
         AccountAllowsSystemFontFamily(
             *account, base::SysCFStringRefToUTF8(family.get()));
}

}  // namespace blink
