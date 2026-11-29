"""Pinned Chromium source for the bounded macOS spawn transport."""

HEADER = r'''// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#ifndef BASE_PROCESS_CM_SPAWN_TRANSPORT_MAC_H_
#define BASE_PROCESS_CM_SPAWN_TRANSPORT_MAC_H_

#include <optional>
#include "base/containers/span.h"
#include "base/files/scoped_file.h"
#include "base/time/time.h"
#include "base/values.h"

namespace base::internal {
class CmSpawnTransport {
 public:
  explicit CmSpawnTransport(ScopedFD endpoint);
  ~CmSpawnTransport();
  std::optional<DictValue> Transact(DictValue request, span<const int> fds,
                                     int id);
  void Close();
 private:
  bool Wait(short events, TimeTicks deadline);
  bool Send(span<const uint8_t> bytes, span<const int> fds, TimeTicks deadline);
  bool Receive(span<uint8_t> bytes, TimeTicks deadline);
  ScopedFD endpoint_;
};
}  // namespace base::internal
#endif
'''

SOURCE = r'''// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "base/process/cm_spawn_transport_mac.h"

#include <errno.h>
#include <poll.h>
#include <sys/socket.h>
#include <unistd.h>
#include <array>
#include <cstring>
#include <limits>
#include <string>

#include "base/compiler_specific.h"
#include "base/json/json_reader.h"
#include "base/json/json_writer.h"
#include "base/posix/eintr_wrapper.h"

namespace base::internal {
namespace {
constexpr size_t kFrameLimit = 65536;
constexpr size_t kFdLimit = 64;
constexpr size_t kControlSize = CMSG_SPACE(kFdLimit * sizeof(int));
constexpr size_t kReceiveControlSize = 4096;
}

CmSpawnTransport::CmSpawnTransport(ScopedFD endpoint)
    : endpoint_(std::move(endpoint)) {}

CmSpawnTransport::~CmSpawnTransport() = default;

void CmSpawnTransport::Close() {
  if (endpoint_.is_valid()) {
    shutdown(endpoint_.get(), SHUT_RDWR);
    endpoint_.reset();
  }
}

bool CmSpawnTransport::Wait(short events, TimeTicks deadline) {
  if (!endpoint_.is_valid()) {
    return false;
  }
  for (;;) {
    const TimeDelta remaining = deadline - TimeTicks::Now();
    if (!remaining.is_positive()) {
      return false;
    }
    pollfd descriptor{endpoint_.get(), events, 0};
    const int result = poll(&descriptor, 1, static_cast<int>(
        remaining.InMillisecondsRoundedUp()));
    if (result < 0 && errno == EINTR) {
      continue;
    }
    return result > 0 && !(descriptor.revents & (POLLERR | POLLNVAL));
  }
}

bool CmSpawnTransport::Send(span<const uint8_t> bytes, span<const int> fds,
                              TimeTicks deadline) {
  bool first = true;
  while (!bytes.empty()) {
    if (!Wait(POLLOUT, deadline)) {
      return false;
    }
    iovec vector{const_cast<uint8_t*>(bytes.data()), bytes.size()};
    alignas(cmsghdr) std::array<char, kControlSize> control{};
    msghdr message{};
    message.msg_iov = &vector;
    message.msg_iovlen = 1;
    if (first && !fds.empty()) {
      message.msg_control = control.data();
      message.msg_controllen = static_cast<socklen_t>(CMSG_SPACE(fds.size_bytes()));
      cmsghdr* rights = CMSG_FIRSTHDR(&message);
      rights->cmsg_level = SOL_SOCKET;
      rights->cmsg_type = SCM_RIGHTS;
      rights->cmsg_len = static_cast<socklen_t>(CMSG_LEN(fds.size_bytes()));
      UNSAFE_BUFFERS(std::memcpy(CMSG_DATA(rights), fds.data(), fds.size_bytes()));
    }
    const ssize_t sent = sendmsg(endpoint_.get(), &message, MSG_DONTWAIT);
    if (sent < 0 && (errno == EINTR || errno == EAGAIN || errno == EWOULDBLOCK)) {
      continue;
    }
    if (sent <= 0) {
      return false;
    }
    first = false;
    bytes = bytes.subspan(static_cast<size_t>(sent));
  }
  return true;
}

bool CmSpawnTransport::Receive(span<uint8_t> bytes, TimeTicks deadline) {
  while (!bytes.empty()) {
    if (!Wait(POLLIN, deadline)) {
      return false;
    }
    iovec vector{bytes.data(), bytes.size()};
    // Darwin may install rights before truncating the ancillary result.
    alignas(cmsghdr) std::array<char, kReceiveControlSize> control{};
    msghdr message{};
    message.msg_iov = &vector;
    message.msg_iovlen = 1;
    message.msg_control = control.data();
    message.msg_controllen = static_cast<socklen_t>(control.size());
    const ssize_t received = recvmsg(endpoint_.get(), &message, MSG_DONTWAIT);
    if (received < 0 &&
        (errno == EINTR || errno == EAGAIN || errno == EWOULDBLOCK)) {
      continue;
    }
    bool unexpected_control = message.msg_flags & (MSG_CTRUNC | MSG_TRUNC);
    for (cmsghdr* header = CMSG_FIRSTHDR(&message); header;
         header = UNSAFE_BUFFERS(CMSG_NXTHDR(&message, header))) {
      unexpected_control = true;
      if (header->cmsg_level == SOL_SOCKET && header->cmsg_type == SCM_RIGHTS &&
          header->cmsg_len >= CMSG_LEN(0)) {
        const size_t count = (header->cmsg_len - CMSG_LEN(0)) / sizeof(int);
        for (size_t i = 0; i < count; ++i) {
          int fd = -1;
          UNSAFE_BUFFERS(std::memcpy(&fd, CMSG_DATA(header) + i * sizeof(int),
                                    sizeof(fd)));
          ScopedFD rejected(fd);
        }
      }
    }
    if (received <= 0 || unexpected_control) {
      return false;
    }
    bytes = bytes.subspan(static_cast<size_t>(received));
  }
  return true;
}

std::optional<DictValue> CmSpawnTransport::Transact(DictValue request,
                                                   span<const int> fds,
                                                   int id) {
  auto json = WriteJson(request);
  if (!json || json->empty() || json->size() > kFrameLimit ||
      fds.size() > kFdLimit || id <= 0) {
    return std::nullopt;
  }
  const uint32_t size = static_cast<uint32_t>(json->size());
  std::string frame(4, '\0');
  frame[0] = static_cast<char>(size >> 24);
  frame[1] = static_cast<char>(size >> 16);
  frame[2] = static_cast<char>(size >> 8);
  frame[3] = static_cast<char>(size);
  frame.append(*json);
  const TimeTicks deadline = TimeTicks::Now() + Seconds(10);
  std::array<uint8_t, 4> prefix{};
  if (!Send(base::as_byte_span(frame), fds, deadline) || !Receive(prefix, deadline)) {
    Close();
    return std::nullopt;
  }
  const uint32_t length = (uint32_t{prefix[0]} << 24) |
      (uint32_t{prefix[1]} << 16) | (uint32_t{prefix[2]} << 8) | prefix[3];
  if (length == 0 || length > kFrameLimit) {
    Close();
    return std::nullopt;
  }
  std::string body(length, '\0');
  if (!Receive(base::as_writable_byte_span(body), deadline)) {
    Close();
    return std::nullopt;
  }
  auto response = JSONReader::ReadDict(body, JSON_PARSE_RFC, 8);
  if (!response || response->FindInt("v") != 1 ||
      response->FindInt("id") != id || !response->FindBool("ok")) {
    Close();
    return std::nullopt;
  }
  if (!*response->FindBool("ok")) {
    const std::string* error = response->FindString("error");
    if (response->size() != 4 || !error ||
        (*error != "rejected" && *error != "unavailable")) {
      Close();
    }
    return std::nullopt;
  }
  return response;
}
}  // namespace base::internal
'''
