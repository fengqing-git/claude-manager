#include "private_pipe.h"

#include <sddl.h>
#include <winternl.h>

#include <algorithm>
#include <cstring>
#include <vector>

namespace gate {

std::wstring CurrentSid() {
  HANDLE raw = nullptr;
  Check(OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw), "open_token");
  Handle token(raw);
  DWORD size = 0;
  GetTokenInformation(token.get(), TokenUser, nullptr, 0, &size);
  Require(size > 0 && size <= 65536, "token_size");
  std::vector<BYTE> bytes(size);
  Check(GetTokenInformation(token.get(), TokenUser, bytes.data(), size, &size), "token_user");
  LPWSTR text = nullptr;
  Check(ConvertSidToStringSidW(reinterpret_cast<TOKEN_USER*>(bytes.data())->User.Sid, &text), "token_sid");
  std::wstring result(text);
  LocalFree(text);
  return result;
}

namespace {

DWORD Await(HANDLE handle, OVERLAPPED& operation, BOOL complete, DWORD count) {
  if (complete) return count;
  Check(GetLastError() == ERROR_IO_PENDING, "pipe_io");
  const DWORD waited = WaitForSingleObject(operation.hEvent, 5000);
  if (waited != WAIT_OBJECT_0) {
    CancelIoEx(handle, &operation);
    GetOverlappedResult(handle, &operation, &count, TRUE);
    throw Error("pipe_timeout", ERROR_TIMEOUT);
  }
  Check(GetOverlappedResult(handle, &operation, &count, FALSE), "pipe_result");
  return count;
}

template <typename Function>
Function Procedure(const char* name) {
  FARPROC raw = GetProcAddress(GetModuleHandleW(L"ntdll.dll"), name);
  Function function = nullptr;
  static_assert(sizeof(function) == sizeof(raw));
  std::memcpy(&function, &raw, sizeof(raw));
  return function;
}

}  // namespace

PrivatePipe MakePrivatePipe(const std::wstring& name, bool asynchronous) {
  Require(name.starts_with(L"\\\\.\\pipe\\cm-browser-gate-") && name.size() < 160, "pipe_name");
  PSECURITY_DESCRIPTOR descriptor = nullptr;
  const std::wstring sddl = L"D:P(A;;GA;;;" + CurrentSid() + L")";
  Check(ConvertStringSecurityDescriptorToSecurityDescriptorW(
      sddl.c_str(), SDDL_REVISION_1, &descriptor, nullptr), "pipe_security");
  SECURITY_ATTRIBUTES security{sizeof(security), descriptor, FALSE};
  Handle server(CreateNamedPipeW(name.c_str(), PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED |
      FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT |
      PIPE_REJECT_REMOTE_CLIENTS, 1, 65536, 65536, 0, &security));
  const DWORD error = GetLastError();
  LocalFree(descriptor);
  if (server.get() == INVALID_HANDLE_VALUE) throw Error("create_pipe", error);
  Handle event(CreateEventW(nullptr, TRUE, FALSE, nullptr));
  Check(event.get() != nullptr, "connect_event");
  OVERLAPPED connect{};
  connect.hEvent = event.get();
  const BOOL connected = ConnectNamedPipe(server.get(), &connect);
  const DWORD connect_error = GetLastError();
  Require(connected || connect_error == ERROR_IO_PENDING || connect_error == ERROR_PIPE_CONNECTED,
          "connect_pipe_start");
  SECURITY_ATTRIBUTES inheritance{sizeof(inheritance), nullptr, TRUE};
  Handle client(CreateFileW(name.c_str(), GENERIC_READ | GENERIC_WRITE, 0, &inheritance,
      OPEN_EXISTING, asynchronous ? FILE_FLAG_OVERLAPPED : 0, nullptr));
  if (client.get() == INVALID_HANDLE_VALUE) {
    const DWORD client_error = GetLastError();
    CancelIoEx(server.get(), &connect);
    DWORD ignored = 0;
    GetOverlappedResult(server.get(), &connect, &ignored, TRUE);
    throw Error("open_pipe_client", client_error);
  }
  if (!connected && connect_error == ERROR_IO_PENDING) {
    SetLastError(ERROR_IO_PENDING);
    Await(server.get(), connect, FALSE, 0);
  }
  return {std::move(server), std::move(client)};
}

bool ValidClient(HANDLE handle, DWORD expected_server) {
  if (!handle || handle == INVALID_HANDLE_VALUE || GetFileType(handle) != FILE_TYPE_PIPE) return false;
  DWORD flags = 0;
  DWORD server = 0;
  if (!GetNamedPipeInfo(handle, &flags, nullptr, nullptr, nullptr) ||
      flags & (PIPE_SERVER_END | PIPE_TYPE_MESSAGE) ||
      !GetNamedPipeServerProcessId(handle, &server) || server != expected_server) return false;
  using QueryFile = NTSTATUS(NTAPI*)(HANDLE, PIO_STATUS_BLOCK, PVOID, ULONG, FILE_INFORMATION_CLASS);
  using QueryVolume = NTSTATUS(NTAPI*)(HANDLE, PIO_STATUS_BLOCK, PVOID, ULONG, int);
  const auto query_file = Procedure<QueryFile>("NtQueryInformationFile");
  const auto query_volume = Procedure<QueryVolume>("NtQueryVolumeInformationFile");
  if (!query_file || !query_volume) return false;
  IO_STATUS_BLOCK status{};
  struct { ULONG mode; } mode{};
  struct { ULONG type; ULONG characteristics; } device{};
  if (query_file(handle, &status, &mode, sizeof(mode), static_cast<FILE_INFORMATION_CLASS>(16)) < 0 ||
      mode.mode & (0x10 | 0x20) ||
      query_volume(handle, &status, &device, sizeof(device), 4) < 0 ||
      device.type != 0x11 || device.characteristics & 0x10) return false;
  return SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) != 0;
}

void ReadExact(HANDLE handle, std::span<char> bytes, bool asynchronous) {
  const ULONGLONG deadline = GetTickCount64() + 5000;
  while (!bytes.empty()) {
    DWORD count = 0;
    if (asynchronous) {
      Handle event(CreateEventW(nullptr, TRUE, FALSE, nullptr));
      Check(event.get() != nullptr, "read_event");
      OVERLAPPED operation{};
      operation.hEvent = event.get();
      const BOOL complete = ReadFile(handle, bytes.data(), static_cast<DWORD>(bytes.size()), &count, &operation);
      count = Await(handle, operation, complete, count);
    } else {
      DWORD available = 0;
      while (true) {
        Check(PeekNamedPipe(handle, nullptr, 0, nullptr, &available, nullptr), "peek_pipe");
        if (available) break;
        if (GetTickCount64() >= deadline) throw Error("read_timeout", ERROR_TIMEOUT);
        Sleep(5);
      }
      Check(ReadFile(handle, bytes.data(), std::min<DWORD>(available, static_cast<DWORD>(bytes.size())),
                     &count, nullptr), "read_pipe");
    }
    Require(count > 0 && count <= bytes.size(), "read_count");
    bytes = bytes.subspan(count);
  }
}

void WriteExact(HANDLE handle, std::span<const char> bytes, bool asynchronous) {
  Require(!bytes.empty() && bytes.size() <= 65536, "write_bound");
  while (!bytes.empty()) {
    DWORD count = 0;
    if (asynchronous) {
      Handle event(CreateEventW(nullptr, TRUE, FALSE, nullptr));
      Check(event.get() != nullptr, "write_event");
      OVERLAPPED operation{};
      operation.hEvent = event.get();
      const BOOL complete = WriteFile(handle, bytes.data(), static_cast<DWORD>(bytes.size()), &count, &operation);
      count = Await(handle, operation, complete, count);
    } else {
      Check(WriteFile(handle, bytes.data(), static_cast<DWORD>(bytes.size()), &count, nullptr), "write_pipe");
    }
    Require(count > 0 && count <= bytes.size(), "write_count");
    bytes = bytes.subspan(count);
  }
}

}  // namespace gate
