#include <windows.h>
#include <shellapi.h>

#include <array>
#include <cstdio>
#include <string>

#include "dispatch_paths.h"

int wmain(int argc, wchar_t** argv) {
  if (argc != 2) return 2;
  const std::wstring file = cm_build::CanonicalFile(argv[1]);
  if (file.empty() || !cm_build::HasSha256(file,
      "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad") ||
      cm_build::HasSha256(file, std::string(64, '0')) || cm_build::HasSha256(file, "short")) return 3;
  if (!cm_build::IsWithin(L"D:\\owned\\src\\file.py", L"D:\\owned\\src") ||
      cm_build::IsWithin(L"D:\\owned\\src-other\\file.py", L"D:\\owned\\src") ||
      cm_build::IsWithin(L"D:\\owned\\src", L"D:\\owned\\src")) return 4;
  const std::array<std::wstring, 7> values = {
      L"program", L"", L"with spaces", L"quote\"end", L"C:\\space path\\", L"a\\\\\"b", L"\u6e2c\u8a66"};
  std::wstring command;
  for (const auto& value : values) {
    if (!command.empty()) command += L" ";
    command += cm_build::QuoteArgument(value);
  }
  int count = 0;
  auto** parsed = CommandLineToArgvW(command.c_str(), &count);
  bool matched = parsed && count == static_cast<int>(values.size());
  for (int index = 0; matched && index < count; ++index) matched = parsed[index] == values[index];
  if (parsed) LocalFree(parsed);
  if (!matched) return 5;
  HANDLE writable = CreateFileW(file.c_str(), GENERIC_WRITE, FILE_SHARE_READ,
      nullptr, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
  if (writable == INVALID_HANDLE_VALUE) return 6;
  CloseHandle(writable);
  std::wstring canonical;
  HANDLE locked = cm_build::OpenCanonicalFile(file, &canonical);
  if (locked == INVALID_HANDLE_VALUE) return 7;
  writable = CreateFileW(file.c_str(), GENERIC_WRITE, FILE_SHARE_READ,
      nullptr, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
  const bool denied = writable == INVALID_HANDLE_VALUE && GetLastError() == ERROR_SHARING_VIOLATION;
  if (writable != INVALID_HANDLE_VALUE) CloseHandle(writable);
  const bool hashed = cm_build::HandleHasSha256(locked,
      "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
  CloseHandle(locked);
  if (!denied || !hashed) return 8;
  writable = CreateFileW(file.c_str(), GENERIC_WRITE, FILE_SHARE_READ,
      nullptr, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
  if (writable == INVALID_HANDLE_VALUE) return 9;
  CloseHandle(writable);
  std::printf("{\"contract_checks\":17,\"passed\":true}\n");
  return 0;
}
