"""Pinned Chromium source for the macOS process broker client."""

HEADER = r'''// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#ifndef BASE_PROCESS_CM_SPAWN_BROKER_MAC_H_
#define BASE_PROCESS_CM_SPAWN_BROKER_MAC_H_

#include <optional>
#include <string>
#include <string_view>
#include <vector>
#include "base/base_export.h"
#include "base/containers/span.h"
#include "base/files/file_path.h"
#include "base/files/scoped_file.h"
#include "base/process/launch.h"
#include "base/time/time.h"

namespace base {
struct CmBrokerProcess {
  ProcessId pid;
  std::string token;
};
struct CmBrokerStatus {
  bool running;
  std::optional<int> exit_code;
  std::optional<int> signal;
};
BASE_EXPORT bool InitializeCmSpawnBroker(ScopedFD endpoint,
                                          const FilePath& helper_root,
                                          std::string_view helper_name);
BASE_EXPORT bool IsCmSpawnBrokerEnabled();
BASE_EXPORT bool IsCmControlledProcess();
BASE_EXPORT std::optional<ProcessId> CmManagedParentPid();
BASE_EXPORT std::optional<FilePath> CmSingletonDirectory();
BASE_EXPORT std::optional<CmBrokerProcess> CmBrokerLaunch(
    const std::vector<std::string>& argv, const LaunchOptions& options,
    span<const char* const> environment);
BASE_EXPORT std::string CmBrokerToken(ProcessId pid);
BASE_EXPORT std::optional<CmBrokerStatus> CmBrokerQuery(
    ProcessId pid, std::string_view token, int signal = 0);
BASE_EXPORT bool CmBrokerWait(ProcessId pid, std::string_view token,
                               TimeDelta timeout, int* exit_code);
BASE_EXPORT bool CmBrokerTerminate(ProcessId pid, std::string_view token,
                                    bool force, bool wait);
}  // namespace base
#endif
'''

SOURCE = r'''// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "base/process/cm_spawn_broker_mac.h"

#include <fcntl.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <unistd.h>
#include <algorithm>
#include <cstdlib>
#include <limits>
#include <map>
#include <memory>
#include <set>
#include <utility>

#include "base/no_destructor.h"
#include "base/environment.h"
#include "base/files/file_util.h"
#include "base/posix/eintr_wrapper.h"
#include "base/process/cm_spawn_transport_mac.h"
#include "base/strings/string_number_conversions.h"
#include "base/strings/string_util.h"
#include "base/synchronization/lock.h"
#include "base/threading/platform_thread.h"

namespace base {
namespace {
struct State {
  Lock lock;
  bool initialized = false;
  bool enabled = false;
  int64_t next_id = 1;
  dev_t endpoint_device = 0;
  ino_t endpoint_inode = 0;
  std::unique_ptr<internal::CmSpawnTransport> transport;
  std::map<ProcessId, std::string> tokens;
  std::vector<FilePath> helpers;
};

State& GetState() {
  static NoDestructor<State> state;
  return *state;
}

bool ValidToken(std::string_view token) {
  return token.size() == 32 && std::ranges::all_of(token, [](char c) {
    return (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f');
  });
}

std::optional<DictValue> Request(State& state, DictValue request,
                                 span<const int> fds = {}) {
  state.lock.AssertAcquired();
  if (!state.transport || state.next_id > std::numeric_limits<int>::max()) {
    return std::nullopt;
  }
  const int id = static_cast<int>(state.next_id++);
  request.Set("v", 1);
  request.Set("id", id);
  return state.transport->Transact(std::move(request), fds, id);
}

void Invalidate(State& state) {
  state.lock.AssertAcquired();
  state.transport->Close();
}

bool AddString(ListValue& values, std::string_view value, size_t& bytes) {
  if (value.find('\0') != std::string_view::npos || value.size() > 16384 ||
      bytes + value.size() > 60000 || values.size() >= 512) {
    return false;
  }
  bytes += value.size();
  values.Append(value);
  return true;
}

bool AllowedEnvironmentVariable(std::string_view entry) {
  constexpr std::string_view prefixes[] = {
      "HOME=", "TMPDIR=", "PATH=", "LANG=", "LC_CTYPE=", "MallocNanoZone=",
      "OS_ACTIVITY_MODE=", "MACH_PORT_RENDEZVOUS_PEER_VALDATION="};
  return std::ranges::any_of(prefixes, [entry](std::string_view prefix) {
    return entry.starts_with(prefix);
  });
}
}  // namespace

bool InitializeCmSpawnBroker(ScopedFD endpoint, const FilePath& helper_root,
                               std::string_view helper_name) {
  auto& state = GetState();
  AutoLock lock(state.lock);
  if (state.initialized) {
    return false;
  }
  state.initialized = true;
  state.enabled = true;
  if (!helper_root.IsAbsolute() || MakeAbsoluteFilePath(helper_root) != helper_root ||
      helper_name.empty() || helper_name.size() > 128 ||
      helper_name.find_first_of("/\\") != std::string_view::npos ||
      helper_name.find('\0') != std::string_view::npos) {
    return false;
  }
  for (std::string_view suffix : {"", " (Renderer)", " (GPU)"}) {
    const std::string name = std::string(helper_name) + std::string(suffix);
    const FilePath executable = helper_root.Append(name + ".app")
        .Append("Contents").Append("MacOS").Append(name);
    struct stat file{};
    if (MakeAbsoluteFilePath(executable) != executable ||
        !helper_root.IsParent(executable) ||
        lstat(executable.value().c_str(), &file) != 0 || !S_ISREG(file.st_mode)) {
      return false;
    }
    state.helpers.push_back(executable);
  }
  sockaddr_un peer{};
  socklen_t length = sizeof(peer);
  int type = 0;
  socklen_t type_length = sizeof(type);
  const int flags = fcntl(endpoint.get(), F_GETFD);
  int no_sigpipe = 1;
  struct stat identity{};
  if (!endpoint.is_valid() || flags < 0 ||
      getpeername(endpoint.get(), reinterpret_cast<sockaddr*>(&peer), &length) ||
      peer.sun_family != AF_UNIX ||
      getsockopt(endpoint.get(), SOL_SOCKET, SO_TYPE, &type, &type_length) ||
      type != SOCK_STREAM || fstat(endpoint.get(), &identity) ||
      fcntl(endpoint.get(), F_SETFD, flags | FD_CLOEXEC) ||
      setsockopt(endpoint.get(), SOL_SOCKET, SO_NOSIGPIPE, &no_sigpipe,
                 sizeof(no_sigpipe))) {
    return false;
  }
  state.endpoint_device = identity.st_dev;
  state.endpoint_inode = identity.st_ino;
  state.transport = std::make_unique<internal::CmSpawnTransport>(std::move(endpoint));
  return true;
}

bool IsCmSpawnBrokerEnabled() {
  auto& state = GetState();
  AutoLock lock(state.lock);
  return state.enabled;
}

std::optional<ProcessId> CmManagedParentPid() {
  const char* text = std::getenv("CM_CHROMIUM_PARENT_PID");
  int pid = 0;
  if (!text || !StringToInt(text, &pid) || pid <= 1 ||
      NumberToString(pid) != text) {
    return std::nullopt;
  }
  return pid;
}

bool IsCmControlledProcess() {
  return IsCmSpawnBrokerEnabled() || std::getenv("CM_CHROMIUM_PARENT_PID") ||
      std::getenv("CM_CHROMIUM_MANAGED_BROWSER");
}

std::optional<FilePath> CmSingletonDirectory() {
  auto text = Environment::Create()->GetVar("CM_CHROMIUM_SINGLETON_DIR");
  if (!text) {
    return std::nullopt;
  }
  FilePath directory(*text);
  const auto name = directory.BaseName().value();
  if (directory.DirName() != FilePath("/private/tmp") ||
      !name.starts_with("cm-browser-") || name.size() != 43 ||
      !ContainsOnlyChars(name.substr(11), "0123456789abcdef") ||
      directory.Append("SingletonSocket").value().size() >=
          sizeof(sockaddr_un{}.sun_path)) {
    return std::nullopt;
  }
  struct stat info{};
  if (lstat(directory.value().c_str(), &info) != 0 || !S_ISDIR(info.st_mode) ||
      info.st_uid != getuid() || (info.st_mode & 07777) != 0700 ||
      MakeAbsoluteFilePath(directory) != directory) {
    return std::nullopt;
  }
  return directory;
}

std::string CmBrokerToken(ProcessId pid) {
  auto& state = GetState();
  AutoLock lock(state.lock);
  const auto found = state.tokens.find(pid);
  return found == state.tokens.end() ? std::string() : found->second;
}

std::optional<CmBrokerProcess> CmBrokerLaunch(
    const std::vector<std::string>& argv, const LaunchOptions& options,
    span<const char* const> environment) {
  auto& state = GetState();
  AutoLock lock(state.lock);
  if (!state.enabled || !state.transport || argv.empty() ||
      !options.real_path.empty() || state.tokens.size() >= 65536) {
    return std::nullopt;
  }
  const FilePath executable(argv.front());
  if (std::ranges::find(state.helpers, executable) == state.helpers.end() ||
      MakeAbsoluteFilePath(executable) != executable) {
    return std::nullopt;
  }
  size_t bytes = 0;
  ListValue arguments;
  for (const auto& argument : argv) {
    if (!AddString(arguments, argument, bytes)) {
      return std::nullopt;
    }
  }
  ListValue variables;
  for (const char* variable : environment) {
    if (!variable || !AllowedEnvironmentVariable(variable)) {
      continue;
    }
    if (!AddString(variables, variable, bytes)) {
      return std::nullopt;
    }
  }
  ListValue mapping;
  std::vector<int> descriptors;
  std::set<int> destinations;
  for (const auto& [source, destination] : options.fds_to_remap) {
    struct stat identity{};
    if (source < 0 || destination < 0 || descriptors.size() >= 61 ||
        !destinations.insert(destination).second || fstat(source, &identity) ||
        (identity.st_dev == state.endpoint_device &&
         identity.st_ino == state.endpoint_inode)) {
      return std::nullopt;
    }
    descriptors.push_back(source);
    mapping.Append(destination);
  }
  ScopedFD null_stdin;
  for (int fd = 0; fd <= 2; ++fd) {
    if (destinations.contains(fd)) {
      continue;
    }
    int source = fd;
    if (fd == 0) {
      null_stdin.reset(HANDLE_EINTR(open("/dev/null", O_RDONLY | O_CLOEXEC)));
      if (!null_stdin.is_valid()) {
        return std::nullopt;
      }
      source = null_stdin.get();
    }
    descriptors.push_back(source);
    mapping.Append(fd);
  }
  DictValue request;
  request.Set("op", "spawn");
  request.Set("argv", std::move(arguments));
  request.Set("env", std::move(variables));
  request.Set("fd_map", std::move(mapping));
  request.Set("cwd", options.current_directory.value());
  request.Set("new_process_group", options.new_process_group);
  request.Set("disclaim_responsibility", options.disclaim_responsibility);
  request.Set("cpu_mitigations", options.enable_cpu_security_mitigations);
  auto response = Request(state, std::move(request), descriptors);
  if (!response) {
    return std::nullopt;
  }
  const auto pid = response->FindInt("pid");
  const std::string* token = response->FindString("token");
  if (response->size() != 5 || !pid || *pid <= 1 || !token || !ValidToken(*token)) {
    Invalidate(state);
    return std::nullopt;
  }
  if (state.tokens.contains(*pid)) {
    DictValue terminate;
    terminate.Set("op", "terminate");
    terminate.Set("pid", *pid);
    terminate.Set("token", *token);
    terminate.Set("signal", 9);
    Request(state, std::move(terminate));
    return std::nullopt;
  }
  // Never replace a token: raw-pid Chromium APIs can outlive an exited child.
  state.tokens.emplace(*pid, *token);
  return CmBrokerProcess{*pid, *token};
}

std::optional<CmBrokerStatus> CmBrokerQuery(ProcessId pid, std::string_view token,
                                            int signal) {
  if (pid <= 1 || !ValidToken(token) || (signal != 0 && signal != 9 && signal != 15)) {
    return std::nullopt;
  }
  auto& state = GetState();
  AutoLock lock(state.lock);
  DictValue request;
  request.Set("op", signal ? "terminate" : "status");
  request.Set("pid", pid);
  request.Set("token", token);
  if (signal) {
    request.Set("signal", signal);
  }
  auto response = Request(state, std::move(request));
  if (!response) {
    return std::nullopt;
  }
  const auto running = response->FindBool("running");
  const auto exit_code = response->FindInt("exit_code");
  const auto exit_signal = response->FindInt("signal");
  if (!running || response->size() != size_t{4} + exit_code.has_value() + exit_signal.has_value() ||
      (exit_code && exit_signal) || (*running && (exit_code || exit_signal)) ||
      (exit_code && (*exit_code < 0 || *exit_code > 255)) ||
      (exit_signal && (*exit_signal <= 0 || *exit_signal > 127)) ||
      (!*running && !exit_code && !exit_signal)) {
    Invalidate(state);
    return std::nullopt;
  }
  return CmBrokerStatus{*running, exit_code, exit_signal};
}

bool CmBrokerWait(ProcessId pid, std::string_view token, TimeDelta timeout,
                   int* exit_code) {
  const TimeTicks deadline = timeout.is_max() ? TimeTicks::Max()
      : TimeTicks::Now() + std::max(timeout, TimeDelta());
  for (;;) {
    auto status = CmBrokerQuery(pid, token);
    if (!status) {
      return false;
    }
    if (!status->running) {
      if (exit_code) {
        *exit_code = status->exit_code.value_or(-1);
      }
      return true;
    }
    const TimeDelta remaining = deadline - TimeTicks::Now();
    if (!remaining.is_positive()) {
      return false;
    }
    PlatformThread::Sleep(std::min(remaining, Milliseconds(10)));
  }
}

bool CmBrokerTerminate(ProcessId pid, std::string_view token, bool force,
                        bool wait) {
  auto status = CmBrokerQuery(pid, token, force ? 9 : 15);
  if (!status) {
    return false;
  }
  if (!wait || !status->running || CmBrokerWait(pid, token, Seconds(60), nullptr)) {
    return true;
  }
  status = CmBrokerQuery(pid, token, 9);
  return status && CmBrokerWait(pid, token, Seconds(10), nullptr);
}
}  // namespace base
'''
