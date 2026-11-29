// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "chrome/common/cm_profile_crypto_io.h"

#include <windows.h>
#include <aclapi.h>

#include <algorithm>
#include <memory>

#include "base/files/file_enumerator.h"
#include "base/containers/span.h"
#include "base/files/file_util.h"
#include "base/no_destructor.h"
#include "base/rand_util.h"
#include "base/strings/string_number_conversions.h"
#include "base/win/scoped_handle.h"
#include "base/win/sid.h"
#include "crypto/secure_util.h"

namespace cm_browser::profile_crypto {
namespace {
using Info = BY_HANDLE_FILE_INFORMATION;
struct LocalFreeDeleter { void operator()(void* p) const { LocalFree(p); } };

bool Same(const Info& a, const Info& b) {
  return a.dwVolumeSerialNumber == b.dwVolumeSerialNumber &&
      a.nFileIndexHigh == b.nFileIndexHigh && a.nFileIndexLow == b.nFileIndexLow &&
      a.nFileSizeHigh == b.nFileSizeHigh && a.nFileSizeLow == b.nFileSizeLow &&
      CompareFileTime(&a.ftLastWriteTime, &b.ftLastWriteTime) == 0;
}

// Chromium grants its own network sandbox write access to Network and cache folders.
bool NetworkSandbox(PSID sid) {
  static const base::NoDestructor<base::win::Sid> capability(
      base::win::Sid::FromNamedCapability(L"lpacChromeNetworkSandbox"));
  return EqualSid(sid, capability->GetPSID());
}

bool Private(HANDLE file) {
  base::win::ScopedHandle token;
  HANDLE raw = nullptr;
  if (!OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw)) { return false; }
  token.Set(raw);
  DWORD needed = 0;
  GetTokenInformation(token.get(), TokenUser, nullptr, 0, &needed);
  if (!needed || needed > 65536) { return false; }
  auto data = std::make_unique<BYTE[]>(needed);
  if (!GetTokenInformation(token.get(), TokenUser, data.get(), needed, &needed)) { return false; }
  PSID user = reinterpret_cast<TOKEN_USER*>(data.get())->User.Sid;
  PSID owner = nullptr;
  PACL acl = nullptr;
  PSECURITY_DESCRIPTOR raw_sd = nullptr;
  if (GetSecurityInfo(file, SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
      &owner, nullptr, &acl, nullptr, &raw_sd) != ERROR_SUCCESS) { return false; }
  std::unique_ptr<void, LocalFreeDeleter> sd(raw_sd);
  // An elevated token's default owner is Administrators rather than the user.
  if (!owner || !acl || (!EqualSid(owner, user) &&
      !IsWellKnownSid(owner, WinLocalSystemSid) &&
      !IsWellKnownSid(owner, WinBuiltinAdministratorsSid))) { return false; }
  for (DWORD index = 0; index < acl->AceCount; ++index) {
    void* raw_ace = nullptr;
    if (!GetAce(acl, index, &raw_ace)) { return false; }
    const auto* header = static_cast<ACE_HEADER*>(raw_ace);
    if (header->AceFlags & INHERIT_ONLY_ACE) { continue; }
    if (header->AceType == ACCESS_DENIED_ACE_TYPE) { continue; }
    if (header->AceType != ACCESS_ALLOWED_ACE_TYPE) { return false; }
    const auto* ace = static_cast<ACCESS_ALLOWED_ACE*>(raw_ace);
    constexpr DWORD writes = FILE_WRITE_DATA | FILE_APPEND_DATA | FILE_WRITE_EA |
        FILE_WRITE_ATTRIBUTES | FILE_DELETE_CHILD | DELETE | WRITE_DAC | WRITE_OWNER |
        GENERIC_WRITE | GENERIC_ALL;
    if (!(ace->Mask & writes)) { continue; }
    PSID sid = const_cast<DWORD*>(&ace->SidStart);
    if (!EqualSid(sid, user) && !IsWellKnownSid(sid, WinLocalSystemSid) &&
        !IsWellKnownSid(sid, WinBuiltinAdministratorsSid) && !NetworkSandbox(sid)) { return false; }
  }
  return true;
}

bool PlainParents(const base::FilePath& path) {
  if (!path.IsAbsolute() || path.ReferencesParent()) { return false; }
  for (auto parent = path.DirName();;) {
    DWORD attributes = GetFileAttributesW(parent.value().c_str());
    if (attributes == INVALID_FILE_ATTRIBUTES || !(attributes & FILE_ATTRIBUTE_DIRECTORY) ||
        (attributes & FILE_ATTRIBUTE_REPARSE_POINT)) { return false; }
    auto next = parent.DirName();
    if (next == parent) { return true; }
    parent = next;
  }
}

base::win::ScopedHandle Open(const base::FilePath& path, bool directory, Info* info) {
  if (!PlainParents(path)) { return {}; }
  base::win::ScopedHandle handle(CreateFileW(path.value().c_str(),
      FILE_READ_DATA | FILE_READ_ATTRIBUTES | READ_CONTROL,
      FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, nullptr, OPEN_EXISTING,
      FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS, nullptr));
  if (!handle.is_valid() || !GetFileInformationByHandle(handle.get(), info) ||
      (info->dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) ||
      !!(info->dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != directory ||
      (!directory && info->nNumberOfLinks != 1) || !Private(handle.get())) { return {}; }
  return handle;
}

std::optional<Info> Stat(const base::FilePath& path) {
  Info info{};
  auto handle = Open(path, false, &info);
  return handle.is_valid() ? std::make_optional(info) : std::nullopt;
}
}  // namespace

bool SafeRoot(const base::FilePath& root) {
  Info info{};
  return Open(root, true, &info).is_valid();
}
bool SafeFile(const base::FilePath& path) { return Stat(path).has_value(); }

std::optional<std::vector<base::FilePath>> Files(const base::FilePath& root) {
  if (!SafeRoot(root)) { return std::nullopt; }
  std::vector<base::FilePath> result;
  base::FileEnumerator walk(root, true, base::FileEnumerator::FILES |
      base::FileEnumerator::DIRECTORIES);
  for (auto path = walk.Next(); !path.empty(); path = walk.Next()) {
    // The process singleton holds this one delete-on-close file during preflight.
    if (path.DirName() == root && path.BaseName().value() == L"lockfile") { continue; }
    const DWORD attributes = GetFileAttributesW(path.value().c_str());
    if (attributes == INVALID_FILE_ATTRIBUTES || (attributes & FILE_ATTRIBUTE_REPARSE_POINT)) {
      return std::nullopt;
    }
    if (attributes & FILE_ATTRIBUTE_DIRECTORY) {
      if (!SafeRoot(path)) { return std::nullopt; }
    } else {
      if (!SafeFile(path) || result.size() >= 100000) { return std::nullopt; }
      result.push_back(std::move(path));
    }
  }
  return walk.GetError() == base::File::FILE_OK ? std::make_optional(std::move(result)) : std::nullopt;
}

std::optional<std::string> Read(const base::FilePath& path, size_t limit) {
  Info before{}, after{};
  auto input = Open(path, false, &before);
  const uint64_t size = (static_cast<uint64_t>(before.nFileSizeHigh) << 32) | before.nFileSizeLow;
  if (!input.is_valid() || size > limit) { return std::nullopt; }
  std::string value(static_cast<size_t>(size), '\0');
  size_t offset = 0;
  bool valid = true;
  while (offset < value.size()) {
    DWORD count = 0;
    if (!ReadFile(input.get(), base::as_writable_byte_span(value).subspan(offset).data(),
        static_cast<DWORD>(std::min<size_t>(value.size() - offset, 1024 * 1024)),
        &count, nullptr) || !count) { valid = false; break; }
    offset += count;
  }
  auto final = Stat(path);
  if (!valid || !GetFileInformationByHandle(input.get(), &after) || !final ||
      !Same(before, after) || !Same(before, *final)) {
    crypto::SecureZeroBuffer(base::as_writable_byte_span(value));
    return std::nullopt;
  }
  return value;
}

bool Replace(const base::FilePath& path, std::string_view value) {
  if (!SafeRoot(path.DirName())) { return false; }
  auto before = Stat(path);
  if (!before && GetFileAttributesW(path.value().c_str()) != INVALID_FILE_ATTRIBUTES) { return false; }
  if (!before && GetLastError() != ERROR_FILE_NOT_FOUND) { return false; }
  auto temporary = path.AddExtensionASCII("cm-rekey-" + base::HexEncode(base::RandBytesAsVector(16)));
  base::win::ScopedHandle output(CreateFileW(temporary.value().c_str(), GENERIC_WRITE | READ_CONTROL,
      0, nullptr, CREATE_NEW, FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT, nullptr));
  bool valid = output.is_valid() && Private(output.get());
  size_t offset = 0;
  while (valid && offset < value.size()) {
    DWORD count = 0;
    valid = WriteFile(output.get(), base::as_byte_span(value).subspan(offset).data(),
        static_cast<DWORD>(std::min<size_t>(value.size() - offset, 1024 * 1024)), &count, nullptr) && count;
    offset += count;
  }
  valid = valid && FlushFileBuffers(output.get());
  output.Close();
  auto current = Stat(path);
  valid = valid && (before ? current && Same(*before, *current) :
      !current && GetFileAttributesW(path.value().c_str()) == INVALID_FILE_ATTRIBUTES &&
      GetLastError() == ERROR_FILE_NOT_FOUND);
  if (valid) {
    valid = MoveFileExW(temporary.value().c_str(), path.value().c_str(),
        MOVEFILE_WRITE_THROUGH | (before ? MOVEFILE_REPLACE_EXISTING : 0));
  }
  if (!valid) { DeleteFileW(temporary.value().c_str()); }
  return valid && SafeFile(path);
}
}  // namespace cm_browser::profile_crypto
