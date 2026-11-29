#include "common.h"

#include <aclapi.h>
#include <bcrypt.h>
#include <sddl.h>

#include <algorithm>
#include <cstring>

namespace core_wfp {

void Check(DWORD status, const char* operation) { if (status) throw Error{operation, status}; }
void Require(bool value, const char* operation) { if (!value) throw Error{operation, ERROR_INVALID_DATA}; }
bool Nonce(const std::string& value) {
  return value.size() == 32 && std::all_of(value.begin(), value.end(), [](char c) {
    return (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f');
  });
}
bool Hex(const std::string& value, size_t bytes) {
  return value.size() == bytes * 2 && std::all_of(value.begin(), value.end(), [](char c) {
    return (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f');
  });
}
std::string Narrow(const std::wstring& value) {
  Require(std::all_of(value.begin(), value.end(), [](wchar_t c) { return c > 0 && c < 128; }), "ascii_path");
  return std::string(value.begin(), value.end());
}
std::wstring Wide(const std::string& value) {
  Require(std::all_of(value.begin(), value.end(), [](char c) { return c > 0 && c < 127; }), "ascii_value");
  return std::wstring(value.begin(), value.end());
}
std::string HexBytes(const BYTE* data, size_t size) {
  constexpr char alphabet[] = "0123456789abcdef";
  std::string result;
  for (size_t index = 0; index < size; ++index) {
    result += alphabet[data[index] >> 4]; result += alphabet[data[index] & 15];
  }
  return result;
}
std::vector<BYTE> Unhex(const std::string& value) {
  Require(value.size() >= 4 && value.size() <= 16384 && value.size() % 2 == 0 && Hex(value, value.size() / 2), "app_id_hex");
  auto digit = [](char c) { return c <= '9' ? c - '0' : c - 'a' + 10; };
  std::vector<BYTE> result;
  for (size_t index = 0; index < value.size(); index += 2)
    result.push_back(static_cast<BYTE>((digit(value[index]) << 4) | digit(value[index + 1])));
  Require(result.size() % 2 == 0 && result[result.size() - 1] == 0 && result[result.size() - 2] == 0, "app_id_utf16_end");
  for (size_t index = 0; index + 2 < result.size(); index += 2)
    Require((result[index] || result[index + 1]), "app_id_embedded_null");
  return result;
}
std::string GuidText(const GUID& value) {
  RPC_WSTR text = nullptr;
  Check(UuidToStringW(&value, &text), "guid_text");
  const std::string result = Narrow(reinterpret_cast<wchar_t*>(text));
  RpcStringFreeW(&text);
  return result;
}
bool Same(const GUID& first, const GUID& second) { return std::memcmp(&first, &second, sizeof(GUID)) == 0; }
GUID ParseGuid(const std::string& value) {
  GUID result{}; auto text = Wide(value);
  Check(UuidFromStringW(reinterpret_cast<RPC_WSTR>(text.data()), &result), "guid_parse");
  const GUID zero{};
  Require(!Same(result, zero) && GuidText(result) == value, "canonical_nonzero_guid");
  return result;
}
GUID FreshGuid() {
  GUID result{}; const auto status = UuidCreate(&result);
  if (status != RPC_S_OK && status != RPC_S_UUID_LOCAL_ONLY) Check(status, "guid_generate");
  return result;
}
std::filesystem::path ModuleDirectory() {
  std::array<wchar_t, 32768> text{};
  const DWORD size = GetModuleFileNameW(nullptr, text.data(), static_cast<DWORD>(text.size()));
  Require(size && size < text.size(), "module_path");
  return std::filesystem::path(text.data()).parent_path();
}
void Ordinary(const std::filesystem::path& path) {
  Require(path.is_absolute() && path == path.lexically_normal(), "canonical_path");
  for (auto current = path; !current.empty();) {
    const DWORD attributes = GetFileAttributesW(current.c_str());
    Require(attributes != INVALID_FILE_ATTRIBUTES && !(attributes & FILE_ATTRIBUTE_REPARSE_POINT), "ordinary_path");
    const auto parent = current.parent_path(); if (parent == current) break; current = parent;
  }
}
std::wstring CanonicalName(HANDLE file) {
  std::array<wchar_t, 32768> text{};
  const DWORD size = GetFinalPathNameByHandleW(file, text.data(), static_cast<DWORD>(text.size()), FILE_NAME_NORMALIZED | VOLUME_NAME_DOS);
  Require(size && size < text.size(), "handle_path");
  std::wstring result(text.data(), size);
  Require(result.starts_with(L"\\\\?\\"), "dos_handle_path");
  return result.substr(4);
}
Handle OpenRegular(const std::filesystem::path& path, unsigned long long maximum) {
  Ordinary(path);
  Handle file(CreateFileW(path.c_str(), GENERIC_READ | READ_CONTROL, FILE_SHARE_READ, nullptr, OPEN_EXISTING,
                          FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_SEQUENTIAL_SCAN, nullptr));
  if (file.value == INVALID_HANDLE_VALUE) throw Error{"open_regular", GetLastError()};
  BY_HANDLE_FILE_INFORMATION info{};
  if (!GetFileInformationByHandle(file.value, &info)) throw Error{"file_information", GetLastError()};
  Require(GetFileType(file.value) == FILE_TYPE_DISK && !(info.dwFileAttributes &
      (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT)) && info.nNumberOfLinks == 1 &&
      FileSize(file.value) <= maximum && _wcsicmp(CanonicalName(file.value).c_str(), path.c_str()) == 0, "regular_file_shape");
  return file;
}
unsigned long long FileSize(HANDLE file) {
  LARGE_INTEGER size{};
  if (!GetFileSizeEx(file, &size)) throw Error{"file_size", GetLastError()};
  Require(size.QuadPart >= 0, "nonnegative_file_size");
  return static_cast<unsigned long long>(size.QuadPart);
}
std::string FileId(HANDLE file) {
  FILE_ID_INFO info{};
  if (!GetFileInformationByHandleEx(file, FileIdInfo, &info, sizeof(info))) throw Error{"file_id", GetLastError()};
  std::string value = "0";
  for (int index = 15; index >= 0; --index) {
    unsigned carry = info.FileId.Identifier[index];
    for (auto digit = value.rbegin(); digit != value.rend(); ++digit) {
      const unsigned number = static_cast<unsigned>(*digit - '0') * 256 + carry;
      *digit = static_cast<char>('0' + number % 10); carry = number / 10;
    }
    while (carry) { value.insert(value.begin(), static_cast<char>('0' + carry % 10)); carry /= 10; }
  }
  return value;
}
std::string FileHash(HANDLE file) {
  LARGE_INTEGER start{};
  if (!SetFilePointerEx(file, start, nullptr, FILE_BEGIN)) throw Error{"hash_seek", GetLastError()};
  BCRYPT_ALG_HANDLE algorithm = nullptr; BCRYPT_HASH_HANDLE hash = nullptr;
  Check(static_cast<DWORD>(BCryptOpenAlgorithmProvider(&algorithm, BCRYPT_SHA256_ALGORITHM, nullptr, 0)), "hash_algorithm");
  try {
    Check(static_cast<DWORD>(BCryptCreateHash(algorithm, &hash, nullptr, 0, nullptr, 0, 0)), "hash_create");
    std::array<BYTE, 65536> data{}; DWORD size = 0;
    for (;;) {
      if (!ReadFile(file, data.data(), static_cast<DWORD>(data.size()), &size, nullptr)) throw Error{"hash_read", GetLastError()};
      if (!size) break;
      Check(static_cast<DWORD>(BCryptHashData(hash, data.data(), size, 0)), "hash_data");
    }
    std::array<BYTE, 32> result{};
    Check(static_cast<DWORD>(BCryptFinishHash(hash, result.data(), static_cast<ULONG>(result.size()), 0)), "hash_finish");
    BCryptDestroyHash(hash); BCryptCloseAlgorithmProvider(algorithm, 0);
    return HexBytes(result.data(), result.size());
  } catch (...) {
    if (hash) BCryptDestroyHash(hash);
    BCryptCloseAlgorithmProvider(algorithm, 0); throw;
  }
}
std::vector<BYTE> ApplicationId(const std::filesystem::path& path) {
  FWP_BYTE_BLOB* blob = nullptr;
  Check(FwpmGetAppIdFromFileName0(path.c_str(), &blob), "application_id");
  if (!blob || !blob->data || blob->size < 2 || blob->size > 8192) {
    if (blob) FwpmFreeMemory0(reinterpret_cast<void**>(&blob));
    throw Error{"application_id_shape", ERROR_INVALID_DATA};
  }
  const std::vector<BYTE> result(blob->data, blob->data + blob->size);
  FwpmFreeMemory0(reinterpret_cast<void**>(&blob));
  Unhex(HexBytes(result.data(), result.size()));
  return result;
}

}  // namespace core_wfp
