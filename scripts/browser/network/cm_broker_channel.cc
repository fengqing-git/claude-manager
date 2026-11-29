// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "services/network/cm_broker_channel.h"

#include <atomic>
#include <cerrno>
#include <condition_variable>
#include <deque>
#include <mutex>
#include <thread>
#include <utility>

#include "base/task/bind_post_task.h"
#include "base/containers/span.h"
#include "base/functional/bind.h"
#include "base/memory/weak_ptr.h"
#include "build/build_config.h"
#include "services/network/cm_broker_protocol.h"

#if BUILDFLAG(IS_WIN)
#include <windows.h>
#include "base/win/scoped_handle.h"
#else
#include <fcntl.h>
#include <sys/socket.h>
#include <unistd.h>
#include "base/files/scoped_file.h"
#endif

namespace network::cm {
namespace {

class PlatformChannel final : public BrokerChannel {
 public:
  explicit PlatformChannel(mojo::PlatformHandle handle)
      : endpoint_(std::move(handle)) {}

  ~PlatformChannel() override { Close(); }

  bool Start(DataCallback data, ErrorCallback error) override {
    if (started_ || !ValidateEndpoint()) {
      return false;
    }
    started_ = true;
    consumer_ = std::move(data);
    data_ = base::BindPostTaskToCurrentDefault(base::BindRepeating(
        &PlatformChannel::DeliverBytes, weak_factory_.GetWeakPtr()));
    error_ = base::BindPostTaskToCurrentDefault(std::move(error));
    reader_ = std::thread([this] { ReadLoop(); });
    writer_ = std::thread([this] { WriteLoop(); });
    return !stopped_;
  }

  bool Send(std::string frame) override {
    std::lock_guard<std::mutex> lock(mutex_);
    if (stopped_ || frame.size() > kMaxFrame + 4 ||
        queued_bytes_ + frame.size() > kMaxPending * (kMaxFrame + 4)) {
      return false;
    }
    queued_bytes_ += frame.size();
    outgoing_.push_back(std::move(frame));
    ready_.notify_one();
    return true;
  }

  void Close() override {
    Stop();
    if (reader_.joinable()) {
      reader_.join();
    }
    if (writer_.joinable()) {
      writer_.join();
    }
    std::lock_guard<std::mutex> lock(mutex_);
    outgoing_.clear();
    queued_bytes_ = 0;
  }

 private:
  bool ValidateEndpoint() {
#if BUILDFLAG(IS_WIN)
    ULONG server_pid = 0;
    if (!endpoint_.is_handle() || !endpoint_.is_valid_handle() ||
        GetFileType(endpoint_.GetHandle().get()) != FILE_TYPE_PIPE ||
        !GetNamedPipeServerProcessId(endpoint_.GetHandle().get(), &server_pid) ||
        server_pid == 0) {
      return false;
    }
    stop_event_.Set(CreateEventW(nullptr, TRUE, FALSE, nullptr));
    return stop_event_.is_valid();
#else
    if (!endpoint_.is_fd() || !endpoint_.is_valid_fd()) {
      return false;
    }
    const int fd = endpoint_.GetFD().get();
    sockaddr_storage address{};
    socklen_t length = sizeof(address);
    int type = 0;
    socklen_t type_length = sizeof(type);
    if (getsockname(fd, reinterpret_cast<sockaddr*>(&address), &length) != 0 ||
        address.ss_family != AF_UNIX ||
        getsockopt(fd, SOL_SOCKET, SO_TYPE, &type, &type_length) != 0 ||
        type != SOCK_STREAM) {
      return false;
    }
    length = sizeof(address);
    if (getpeername(fd, reinterpret_cast<sockaddr*>(&address), &length) != 0 ||
        address.ss_family != AF_UNIX) {
      return false;
    }
    const int flags = fcntl(fd, F_GETFL);
    if (flags < 0 || fcntl(fd, F_SETFL, flags & ~O_NONBLOCK) != 0) {
      return false;
    }
#if defined(SO_NOSIGPIPE)
    const int enabled = 1;
    if (setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &enabled, sizeof(enabled)) != 0) {
      return false;
    }
#endif
    return true;
#endif
  }

  bool Stop() {
    if (stopped_.exchange(true)) {
      return false;
    }
    ready_.notify_all();
#if BUILDFLAG(IS_WIN)
    if (stop_event_.is_valid()) {
      SetEvent(stop_event_.get());
    }
#else
    if (endpoint_.is_valid_fd()) {
      shutdown(endpoint_.GetFD().get(), SHUT_RDWR);
    }
#endif
    return true;
  }

  void Failed() {
    if (Stop()) {
      error_.Run();
    }
  }

  int Transfer(bool reading, base::span<char> bytes) {
#if BUILDFLAG(IS_WIN)
    base::win::ScopedHandle event(CreateEventW(nullptr, TRUE, FALSE, nullptr));
    if (!event.is_valid()) {
      return -1;
    }
    OVERLAPPED operation{};
    operation.hEvent = event.get();
    DWORD transferred = 0;
    const HANDLE pipe = endpoint_.GetHandle().get();
    const DWORD length = static_cast<DWORD>(bytes.size());
    const BOOL completed = reading
                               ? ReadFile(pipe, bytes.data(), length,
                                          &transferred, &operation)
                               : WriteFile(pipe, bytes.data(), length,
                                           &transferred, &operation);
    if (completed) {
      return static_cast<int>(transferred);
    }
    if (GetLastError() != ERROR_IO_PENDING) {
      return -1;
    }
    const HANDLE events[] = {stop_event_.get(), event.get()};
    const DWORD result = WaitForMultipleObjects(2, events, FALSE, INFINITE);
    if (result != WAIT_OBJECT_0 + 1) {
      CancelIoEx(pipe, &operation);
      GetOverlappedResult(pipe, &operation, &transferred, TRUE);
      return -1;
    }
    return GetOverlappedResult(pipe, &operation, &transferred, FALSE)
               ? static_cast<int>(transferred)
               : -1;
#else
    ssize_t result;
    do {
      if (reading) {
        result = recv(endpoint_.GetFD().get(), bytes.data(), bytes.size(), 0);
      } else {
#if defined(MSG_NOSIGNAL)
        constexpr int flags = MSG_NOSIGNAL;
#else
        constexpr int flags = 0;
#endif
        result = send(endpoint_.GetFD().get(), bytes.data(), bytes.size(), flags);
      }
    } while (result < 0 && errno == EINTR && !stopped_);
    return static_cast<int>(result);
#endif
  }

  void ReadLoop() {
    while (!stopped_) {
      std::string bytes(kMaxData, '\0');
      const int count = Transfer(true, base::span<char>(bytes));
      if (count <= 0) {
        Failed();
        return;
      }
      bytes.resize(static_cast<size_t>(count));
      const size_t waiting = posted_bytes_.fetch_add(bytes.size());
      if (waiting + bytes.size() > kMaxPending * (kMaxFrame + 4)) {
        Failed();
        return;
      }
      data_.Run(std::move(bytes));
    }
  }

  void DeliverBytes(std::string bytes) {
    posted_bytes_ -= bytes.size();
    if (!stopped_) {
      consumer_.Run(std::move(bytes));
    }
  }

  void WriteLoop() {
    while (!stopped_) {
      std::string frame;
      {
        std::unique_lock<std::mutex> lock(mutex_);
        ready_.wait(lock, [this] { return stopped_ || !outgoing_.empty(); });
        if (stopped_) {
          return;
        }
        frame = std::move(outgoing_.front());
        outgoing_.pop_front();
        queued_bytes_ -= frame.size();
      }
      size_t offset = 0;
      while (offset < frame.size() && !stopped_) {
        const int count =
            Transfer(false, base::span<char>(frame).subspan(offset));
        if (count <= 0) {
          Failed();
          return;
        }
        offset += static_cast<size_t>(count);
      }
    }
  }

  mojo::PlatformHandle endpoint_;
  std::atomic<bool> stopped_{false};
  bool started_ = false;
  std::mutex mutex_;
  std::condition_variable ready_;
  std::deque<std::string> outgoing_;
  size_t queued_bytes_ = 0;
  std::atomic<size_t> posted_bytes_{0};
  DataCallback consumer_;
  DataCallback data_;
  ErrorCallback error_;
  std::thread reader_;
  std::thread writer_;
#if BUILDFLAG(IS_WIN)
  base::win::ScopedHandle stop_event_;
#endif
  base::WeakPtrFactory<PlatformChannel> weak_factory_{this};
};

}  // namespace

std::unique_ptr<BrokerChannel> CreatePlatformChannel(
    mojo::PlatformHandle handle) {
  return std::make_unique<PlatformChannel>(std::move(handle));
}

}  // namespace network::cm
