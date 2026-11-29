#include "dispatch_paths.h"

#include <bcrypt.h>

#include <array>
#include <cwchar>
#include <filesystem>
#include <vector>

namespace cm_build {
namespace {

struct HashState {
  BCRYPT_ALG_HANDLE algorithm = nullptr;
  BCRYPT_HASH_HANDLE hash = nullptr;
  std::vector<UCHAR> object;
  ~HashState() {
    if (hash) BCryptDestroyHash(hash);
    if (algorithm) BCryptCloseAlgorithmProvider(algorithm, 0);
  }
};

}  // namespace

std::wstring AbsolutePath(std::wstring_view input) {
  std::wstring value(input);
  DWORD length = GetFullPathNameW(value.c_str(), 0, nullptr, nullptr);
  if (!length || length > 4096) return {};
  std::wstring absolute(length, L'\0');
  const DWORD written = GetFullPathNameW(value.c_str(), length, absolute.data(), nullptr);
  if (!written || written >= length) return {};
  absolute.resize(written);
  if (absolute.size() < 3 || absolute[1] != L':' || absolute[2] != L'\\') return {};
  return absolute;
}

HANDLE OpenCanonicalFile(std::wstring_view input, std::wstring* output) {
  const std::wstring absolute = AbsolutePath(input);
  if (absolute.empty()) return INVALID_HANDLE_VALUE;
  for (auto part = std::filesystem::path(absolute); !part.empty();) {
    DWORD attributes = GetFileAttributesW((L"\\\\?\\" + part.native()).c_str());
    if (attributes == INVALID_FILE_ATTRIBUTES ||
        (attributes & FILE_ATTRIBUTE_REPARSE_POINT)) return INVALID_HANDLE_VALUE;
    const auto parent = part.parent_path();
    if (parent == part) break;
    part = parent;
  }
  HANDLE file = CreateFileW((L"\\\\?\\" + absolute).c_str(), GENERIC_READ, FILE_SHARE_READ,
      nullptr, OPEN_EXISTING, FILE_FLAG_OPEN_REPARSE_POINT, nullptr);
  if (file == INVALID_HANDLE_VALUE) return INVALID_HANDLE_VALUE;
  BY_HANDLE_FILE_INFORMATION info = {};
  const bool ordinary = GetFileInformationByHandle(file, &info) &&
      !(info.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT));
  DWORD needed = GetFinalPathNameByHandleW(file, nullptr, 0, FILE_NAME_NORMALIZED);
  if (!ordinary || !needed || needed >= 4096) {
    CloseHandle(file);
    return INVALID_HANDLE_VALUE;
  }
  std::wstring canonical(needed + 1, L'\0');
  DWORD result = GetFinalPathNameByHandleW(file, canonical.data(), needed + 1, FILE_NAME_NORMALIZED);
  if (!result || result > needed) {
    CloseHandle(file);
    return INVALID_HANDLE_VALUE;
  }
  canonical.resize(result);
  if (canonical.starts_with(L"\\\\?\\")) canonical.erase(0, 4);
  *output = canonical;
  return file;
}

std::wstring CanonicalFile(std::wstring_view input) {
  std::wstring canonical;
  HANDLE file = OpenCanonicalFile(input, &canonical);
  if (file == INVALID_HANDLE_VALUE) return {};
  CloseHandle(file);
  return canonical;
}

std::wstring CanonicalDirectory(std::wstring_view input) {
  const auto absolute = AbsolutePath(input);
  if (absolute.empty()) return {};
  for (auto part = std::filesystem::path(absolute); !part.empty();) {
    const DWORD attributes = GetFileAttributesW((L"\\\\?\\" + part.native()).c_str());
    if (attributes == INVALID_FILE_ATTRIBUTES || !(attributes & FILE_ATTRIBUTE_DIRECTORY) ||
        (attributes & FILE_ATTRIBUTE_REPARSE_POINT)) return {};
    const auto parent = part.parent_path();
    if (parent == part) break;
    part = parent;
  }
  HANDLE directory = CreateFileW((L"\\\\?\\" + absolute).c_str(), FILE_READ_ATTRIBUTES,
      FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, nullptr, OPEN_EXISTING,
      FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT, nullptr);
  if (directory == INVALID_HANDLE_VALUE) return {};
  DWORD needed = GetFinalPathNameByHandleW(directory, nullptr, 0, FILE_NAME_NORMALIZED);
  if (!needed || needed > 4096) { CloseHandle(directory); return {}; }
  std::wstring result(needed + 1, L'\0');
  const DWORD written = GetFinalPathNameByHandleW(directory, result.data(), needed + 1, FILE_NAME_NORMALIZED);
  CloseHandle(directory);
  if (!written || written > needed) return {};
  result.resize(written);
  if (result.starts_with(L"\\\\?\\")) result.erase(0, 4);
  return result;
}

bool IsWithin(std::wstring_view path, std::wstring_view root) {
  return path.size() > root.size() && path[root.size()] == L'\\' &&
      _wcsnicmp(path.data(), root.data(), root.size()) == 0;
}

bool HasSha256(std::wstring_view path, std::string_view expected) {
  std::wstring canonical;
  HANDLE file = OpenCanonicalFile(path, &canonical);
  if (file == INVALID_HANDLE_VALUE) return false;
  const bool matched = HandleHasSha256(file, expected);
  CloseHandle(file);
  return matched;
}

bool HandleHasSha256(HANDLE file, std::string_view expected) {
  LARGE_INTEGER zero = {}, size = {};
  if (expected.size() != 64 || !GetFileSizeEx(file, &size) || size.QuadPart > 1024 * 1024 ||
      !SetFilePointerEx(file, zero, nullptr, FILE_BEGIN)) return false;
  HashState state;
  DWORD object_size = 0, returned = 0;
  bool valid = BCryptOpenAlgorithmProvider(&state.algorithm, BCRYPT_SHA256_ALGORITHM, nullptr, 0) >= 0 &&
      BCryptGetProperty(state.algorithm, BCRYPT_OBJECT_LENGTH,
          reinterpret_cast<PUCHAR>(&object_size), sizeof(object_size), &returned, 0) >= 0 &&
      returned == sizeof(object_size) && object_size > 0 && object_size < 1024 * 1024;
  state.object.resize(valid ? object_size : 0);
  if (valid) valid = BCryptCreateHash(state.algorithm, &state.hash, state.object.data(), object_size,
      nullptr, 0, 0) >= 0;
  std::array<UCHAR, 65536> bytes;
  while (valid) {
    DWORD count = 0;
    if (!ReadFile(file, bytes.data(), static_cast<DWORD>(bytes.size()), &count, nullptr)) {
      valid = false;
      break;
    }
    if (!count) break;
    valid = BCryptHashData(state.hash, bytes.data(), count, 0) >= 0;
  }
  std::array<UCHAR, 32> hash = {};
  valid = valid && BCryptFinishHash(state.hash, hash.data(), static_cast<ULONG>(hash.size()), 0) >= 0;
  constexpr char digits[] = "0123456789abcdef";
  std::string result;
  for (UCHAR byte : hash) {
    result.push_back(digits[byte >> 4]);
    result.push_back(digits[byte & 15]);
  }
  return valid && result == expected;
}

std::string PathSha256(std::wstring_view path) {
  const int needed = WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, path.data(),
      static_cast<int>(path.size()), nullptr, 0, nullptr, nullptr);
  if (needed <= 0 || needed > 16384) return {};
  std::vector<UCHAR> bytes(needed);
  if (!WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, path.data(),
      static_cast<int>(path.size()), reinterpret_cast<char*>(bytes.data()), needed, nullptr, nullptr)) return {};
  HashState state;
  DWORD size = 0, returned = 0;
  if (BCryptOpenAlgorithmProvider(&state.algorithm, BCRYPT_SHA256_ALGORITHM, nullptr, 0) < 0 ||
      BCryptGetProperty(state.algorithm, BCRYPT_OBJECT_LENGTH, reinterpret_cast<PUCHAR>(&size),
          sizeof(size), &returned, 0) < 0 || returned != sizeof(size) || !size || size > 1024 * 1024) return {};
  state.object.resize(size);
  std::array<UCHAR, 32> hash = {};
  if (BCryptCreateHash(state.algorithm, &state.hash, state.object.data(), size, nullptr, 0, 0) < 0 ||
      BCryptHashData(state.hash, bytes.data(), static_cast<ULONG>(bytes.size()), 0) < 0 ||
      BCryptFinishHash(state.hash, hash.data(), static_cast<ULONG>(hash.size()), 0) < 0) return {};
  constexpr char digits[] = "0123456789abcdef";
  std::string result;
  for (UCHAR byte : hash) { result.push_back(digits[byte >> 4]); result.push_back(digits[byte & 15]); }
  return result;
}

std::wstring QuoteArgument(std::wstring_view value) {
  std::wstring quoted = L"\"";
  size_t slashes = 0;
  for (wchar_t character : value) {
    if (character == L'\\') {
      ++slashes;
      continue;
    }
    quoted.append(character == L'"' ? slashes * 2 + 1 : slashes, L'\\');
    quoted.push_back(character);
    slashes = 0;
  }
  quoted.append(slashes * 2, L'\\');
  quoted.push_back(L'"');
  return quoted;
}

}  // namespace cm_build
