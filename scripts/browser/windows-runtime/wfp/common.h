#pragma once

#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <winsock2.h>
#include <windows.h>
#include <fwpmu.h>
#include <rpc.h>

#include <array>
#include <cwchar>
#include <filesystem>
#include <string>
#include <vector>

namespace core_wfp {

struct Error { const char* operation; DWORD code; };
void Check(DWORD status, const char* operation);
void Require(bool value, const char* operation);
struct Handle {
  HANDLE value = INVALID_HANDLE_VALUE;
  Handle() = default;
  explicit Handle(HANDLE handle) : value(handle) {}
  Handle(const Handle&) = delete;
  Handle& operator=(const Handle&) = delete;
  Handle(Handle&& other) noexcept : value(other.value) { other.value = INVALID_HANDLE_VALUE; }
  ~Handle() { if (value && value != INVALID_HANDLE_VALUE) CloseHandle(value); }
};

bool Nonce(const std::string& value);
bool Hex(const std::string& value, size_t bytes);
std::string Narrow(const std::wstring& value);
std::wstring Wide(const std::string& value);
std::string HexBytes(const BYTE* data, size_t size);
std::vector<BYTE> Unhex(const std::string& value);
std::string GuidText(const GUID& value);
GUID ParseGuid(const std::string& value);
bool Same(const GUID& first, const GUID& second);
GUID FreshGuid();
std::filesystem::path ModuleDirectory();
void Ordinary(const std::filesystem::path& path);
std::wstring CanonicalName(HANDLE file);
Handle OpenRegular(const std::filesystem::path& path, unsigned long long maximum);
std::string FileHash(HANDLE file);
std::string FileId(HANDLE file);
unsigned long long FileSize(HANDLE file);
std::vector<BYTE> ApplicationId(const std::filesystem::path& path);
std::string ReadPrivatePlan(const std::filesystem::path& path);

}  // namespace core_wfp
