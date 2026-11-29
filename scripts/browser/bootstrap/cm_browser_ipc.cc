// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "chrome/common/cm_browser_ipc.h"

#include <array>
#include <cstdint>
#include <limits>

#include "base/containers/span.h"
#include "base/strings/string_number_conversions.h"
#include "build/build_config.h"

#if BUILDFLAG(IS_MAC)
#include <fcntl.h>
#include <poll.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <unistd.h>
#include "base/posix/eintr_wrapper.h"
#elif BUILDFLAG(IS_WIN)
#include <windows.h>
#include <winternl.h>
#include "base/win/scoped_handle.h"
#endif

namespace cm_browser {
namespace {

#if BUILDFLAG(IS_WIN)
bool IsLocalAsyncClientPipe(HANDLE handle) {
  if (!handle || handle == INVALID_HANDLE_VALUE ||
      GetFileType(handle) != FILE_TYPE_PIPE) {
    return false;
  }
  DWORD flags = 0;
  DWORD server = 0;
  if (!GetNamedPipeInfo(handle, &flags, nullptr, nullptr, nullptr) ||
      (flags & (PIPE_SERVER_END | PIPE_TYPE_MESSAGE)) != 0 ||
      !GetNamedPipeServerProcessId(handle, &server) || server == 0) {
    return false;
  }
  using QueryFile = NTSTATUS(NTAPI*)(HANDLE, PIO_STATUS_BLOCK, PVOID, ULONG,
                                    FILE_INFORMATION_CLASS);
  using QueryVolume = NTSTATUS(NTAPI*)(HANDLE, PIO_STATUS_BLOCK, PVOID, ULONG, int);
  const HMODULE module = GetModuleHandleW(L"ntdll.dll");
  const auto query_file = reinterpret_cast<QueryFile>(
      GetProcAddress(module, "NtQueryInformationFile"));
  const auto query_volume = reinterpret_cast<QueryVolume>(
      GetProcAddress(module, "NtQueryVolumeInformationFile"));
  if (!query_file || !query_volume) {
    return false;
  }
  IO_STATUS_BLOCK status = {};
  struct { ULONG mode; } mode = {};
  struct { ULONG type; ULONG characteristics; } device = {};
  constexpr ULONG kSynchronousFlags = 0x10 | 0x20;
  constexpr ULONG kNamedPipeDevice = 0x11;
  constexpr ULONG kRemoteDevice = 0x10;
  if (query_file(handle, &status, &mode, sizeof(mode),
                 static_cast<FILE_INFORMATION_CLASS>(16)) < 0 ||
      (mode.mode & kSynchronousFlags) != 0 ||
      query_volume(handle, &status, &device, sizeof(device), 4) < 0 ||
      device.type != kNamedPipeDevice || (device.characteristics & kRemoteDevice)) {
    return false;
  }
  return SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0);
}
#endif

bool ReadBytes(const mojo::PlatformHandle& endpoint,
               base::span<uint8_t> bytes,
               base::TimeTicks deadline) {
  while (!bytes.empty()) {
#if BUILDFLAG(IS_MAC)
    int milliseconds = -1;
    if (!deadline.is_max()) {
      auto remaining = deadline - base::TimeTicks::Now();
      if (remaining <= base::TimeDelta()) {
        return false;
      }
      milliseconds = static_cast<int>(remaining.InMillisecondsRoundedUp());
    }
    pollfd descriptor{endpoint.GetFD().get(), POLLIN, 0};
    if (HANDLE_EINTR(poll(&descriptor, 1, milliseconds)) <= 0) {
      return false;
    }
    const ssize_t read = HANDLE_EINTR(
        recv(descriptor.fd, bytes.data(), bytes.size(), MSG_DONTWAIT));
    if (read <= 0) {
      return false;
    }
    bytes = bytes.subspan(static_cast<size_t>(read));
#elif BUILDFLAG(IS_WIN)
    base::win::ScopedHandle event(CreateEventW(nullptr, TRUE, FALSE, nullptr));
    if (!event.is_valid()) {
      return false;
    }
    OVERLAPPED operation = {};
    operation.hEvent = event.get();
    DWORD read = 0;
    BOOL complete = ReadFile(endpoint.GetHandle().get(), bytes.data(),
                             static_cast<DWORD>(bytes.size()), &read, &operation);
    if (!complete && GetLastError() == ERROR_IO_PENDING) {
      DWORD wait = INFINITE;
      if (!deadline.is_max()) {
        const auto remaining = deadline - base::TimeTicks::Now();
        wait = remaining.is_positive()
                   ? static_cast<DWORD>(remaining.InMillisecondsRoundedUp()) : 0;
      }
      if (WaitForSingleObject(event.get(), wait) != WAIT_OBJECT_0) {
        CancelIoEx(endpoint.GetHandle().get(), &operation);
        GetOverlappedResult(endpoint.GetHandle().get(), &operation, &read, TRUE);
        return false;
      }
      complete = GetOverlappedResult(endpoint.GetHandle().get(), &operation,
                                     &read, FALSE);
    }
    if (!complete || read == 0) {
      return false;
    }
    bytes = bytes.subspan(read);
#else
    return false;
#endif
  }
  return true;
}

}  // namespace

std::optional<mojo::PlatformHandle> AdoptConnectedEndpoint(std::string_view text) {
  uint64_t value = 0;
  if (text.empty() || !base::StringToUint64(text, &value) ||
      std::to_string(value) != text) {
    return std::nullopt;
  }
#if BUILDFLAG(IS_MAC)
  if (value < 3 || value > std::numeric_limits<int>::max()) {
    return std::nullopt;
  }
  const int fd = static_cast<int>(value);
  sockaddr_un peer = {};
  socklen_t size = sizeof(peer);
  int type = 0;
  socklen_t type_size = sizeof(type);
  const int flags = fcntl(fd, F_GETFD);
  if (flags < 0 || getpeername(fd, reinterpret_cast<sockaddr*>(&peer), &size) != 0 ||
      peer.sun_family != AF_UNIX ||
      getsockopt(fd, SOL_SOCKET, SO_TYPE, &type, &type_size) != 0 ||
      type != SOCK_STREAM || fcntl(fd, F_SETFD, flags | FD_CLOEXEC) != 0) {
    return std::nullopt;
  }
  return mojo::PlatformHandle(base::ScopedFD(fd));
#elif BUILDFLAG(IS_WIN)
  if (value > std::numeric_limits<uintptr_t>::max()) {
    return std::nullopt;
  }
  HANDLE handle = reinterpret_cast<HANDLE>(static_cast<uintptr_t>(value));
  if (!IsLocalAsyncClientPipe(handle)) {
    return std::nullopt;
  }
  return mojo::PlatformHandle(base::win::ScopedHandle(handle));
#else
  return std::nullopt;
#endif
}

bool AreDifferentEndpoints(const mojo::PlatformHandle& first,
                           const mojo::PlatformHandle& second) {
#if BUILDFLAG(IS_MAC)
  struct stat a = {}, b = {};
  return fstat(first.GetFD().get(), &a) == 0 &&
         fstat(second.GetFD().get(), &b) == 0 &&
         (a.st_dev != b.st_dev || a.st_ino != b.st_ino);
#elif BUILDFLAG(IS_WIN)
  return !CompareObjectHandles(first.GetHandle().get(), second.GetHandle().get());
#else
  return false;
#endif
}

bool ValidatePrivateDebugPipes(std::string_view text,
                               const mojo::PlatformHandle& control,
                               const mojo::PlatformHandle& network) {
#if BUILDFLAG(IS_WIN)
  const size_t separator = text.find(',');
  if (separator == std::string_view::npos ||
      text.find(',', separator + 1) != std::string_view::npos ||
      !control.is_valid() || !network.is_valid()) {
    return false;
  }
  std::array<HANDLE, 4> handles = {
      nullptr, nullptr, control.GetHandle().get(), network.GetHandle().get()};
  for (size_t i = 0; i < 2; ++i) {
    const auto part = i == 0 ? text.substr(0, separator) : text.substr(separator + 1);
    uint64_t value = 0;
    if (!base::StringToUint64(part, &value) || value == 0 ||
        value > std::numeric_limits<uint32_t>::max() ||
        std::to_string(value) != part) {
      return false;
    }
    handles[i] = reinterpret_cast<HANDLE>(static_cast<uintptr_t>(value));
  }
  for (size_t i = 0; i < handles.size(); ++i) {
    if (GetFileType(handles[i]) != FILE_TYPE_PIPE) {
      return false;
    }
    for (size_t j = 0; j < i; ++j) {
      if (CompareObjectHandles(handles[i], handles[j])) {
        return false;
      }
    }
  }
  return SetHandleInformation(handles[0], HANDLE_FLAG_INHERIT, 0) &&
         SetHandleInformation(handles[1], HANDLE_FLAG_INHERIT, 0);
#else
  static_cast<void>(text);
  static_cast<void>(control);
  static_cast<void>(network);
  return false;
#endif
}

std::optional<std::string> ReadControlFrame(const mojo::PlatformHandle& endpoint,
                                           base::TimeDelta timeout) {
  const auto deadline = timeout.is_max() ? base::TimeTicks::Max()
                                        : base::TimeTicks::Now() + timeout;
  std::array<uint8_t, 4> prefix;
  if (!ReadBytes(endpoint, prefix, deadline)) {
    return std::nullopt;
  }
  const uint32_t size = (uint32_t{prefix[0]} << 24) |
                        (uint32_t{prefix[1]} << 16) |
                        (uint32_t{prefix[2]} << 8) | prefix[3];
  if (size == 0 || size > 65536) {
    return std::nullopt;
  }
  std::string body(size, '\0');
  if (!ReadBytes(endpoint, base::as_writable_byte_span(body), deadline)) {
    return std::nullopt;
  }
  return body;
}

}  // namespace cm_browser
