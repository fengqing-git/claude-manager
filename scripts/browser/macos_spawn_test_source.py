"""Real private-IPC tests; this does not launch Chromium or validate its sandbox."""

SOURCE = r'''// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "base/process/cm_spawn_broker_mac.h"

#include <fcntl.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <unistd.h>
#include <array>
#include <cstdlib>
#include <cstring>
#include <thread>

#include "base/check.h"
#include "base/compiler_specific.h"
#include "base/environment.h"
#include "base/files/file_util.h"
#include "base/files/scoped_temp_dir.h"
#include "base/json/json_reader.h"
#include "base/json/json_writer.h"
#include "base/process/kill.h"
#include "base/scoped_environment_variable_override.h"
#include "base/strings/string_util.h"
#include "base/uuid.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace base {
namespace {
struct Received {
  DictValue body;
  std::vector<ScopedFD> fds;
};

Received ReadRequest(int fd) {
  std::array<uint8_t, 4> prefix{};
  iovec vector{prefix.data(), prefix.size()};
  alignas(cmsghdr) std::array<char, CMSG_SPACE(64 * sizeof(int))> control{};
  msghdr message{};
  message.msg_iov = &vector;
  message.msg_iovlen = 1;
  message.msg_control = control.data();
  message.msg_controllen = static_cast<socklen_t>(control.size());
  CHECK_EQ(recvmsg(fd, &message, MSG_WAITALL), 4);
  CHECK_EQ(message.msg_flags & MSG_CTRUNC, 0);
  Received received;
  for (cmsghdr* header = CMSG_FIRSTHDR(&message); header;
       header = UNSAFE_BUFFERS(CMSG_NXTHDR(&message, header))) {
    CHECK_EQ(header->cmsg_level, SOL_SOCKET);
    CHECK_EQ(header->cmsg_type, SCM_RIGHTS);
    const size_t count = (header->cmsg_len - CMSG_LEN(0)) / sizeof(int);
    for (size_t i = 0; i < count; ++i) {
      int transferred = -1;
      UNSAFE_BUFFERS(std::memcpy(&transferred, CMSG_DATA(header) + i * sizeof(int),
                                sizeof(transferred)));
      received.fds.emplace_back(transferred);
    }
  }
  const uint32_t length = (uint32_t{prefix[0]} << 24) |
      (uint32_t{prefix[1]} << 16) | (uint32_t{prefix[2]} << 8) | prefix[3];
  CHECK_GT(length, 0u);
  CHECK_LE(length, 65536u);
  std::string body(length, '\0');
  CHECK_EQ(recv(fd, body.data(), body.size(), MSG_WAITALL), static_cast<ssize_t>(length));
  auto parsed = JSONReader::ReadDict(body, JSON_PARSE_RFC);
  CHECK(parsed);
  received.body = std::move(*parsed);
  return received;
}

void Reply(int fd, const DictValue& request, DictValue reply,
           bool wrong_id = false, int unexpected_fd = -1) {
  reply.Set("v", 1);
  reply.Set("id", *request.FindInt("id") + (wrong_id ? 1 : 0));
  reply.Set("ok", true);
  auto json = WriteJson(reply);
  CHECK(json);
  const uint32_t length = static_cast<uint32_t>(json->size());
  std::array<uint8_t, 4> prefix{
      static_cast<uint8_t>(length >> 24), static_cast<uint8_t>(length >> 16),
      static_cast<uint8_t>(length >> 8), static_cast<uint8_t>(length)};
  if (unexpected_fd >= 0) {
    std::string frame(prefix.begin(), prefix.end());
    frame.append(*json);
    std::array<int, 200> descriptors;
    descriptors.fill(unexpected_fd);
    alignas(cmsghdr) std::array<char, CMSG_SPACE(sizeof(descriptors))> control{};
    iovec vector{frame.data(), frame.size()};
    msghdr message{};
    message.msg_iov = &vector;
    message.msg_iovlen = 1;
    message.msg_control = control.data();
    message.msg_controllen = static_cast<socklen_t>(control.size());
    cmsghdr* header = CMSG_FIRSTHDR(&message);
    header->cmsg_level = SOL_SOCKET;
    header->cmsg_type = SCM_RIGHTS;
    header->cmsg_len = static_cast<socklen_t>(CMSG_LEN(sizeof(descriptors)));
    UNSAFE_BUFFERS(std::memcpy(CMSG_DATA(header), descriptors.data(), sizeof(descriptors)));
    CHECK_EQ(sendmsg(fd, &message, 0), static_cast<ssize_t>(frame.size()));
    return;
  }
  // Split framing verifies the client does not assume one read per frame.
  for (uint8_t byte : prefix) {
    CHECK_EQ(send(fd, &byte, 1, 0), 1);
  }
  CHECK_EQ(send(fd, json->data(), json->size(), 0), static_cast<ssize_t>(json->size()));
}

int CountOpenDescriptors() {
  int count = 0;
  for (int fd = 0; fd < 4096; ++fd) {
    count += fcntl(fd, F_GETFD) >= 0;
  }
  return count;
}

DictValue ChildReply(int pid, const std::string& token) {
  DictValue reply;
  reply.Set("pid", pid);
  reply.Set("token", token);
  return reply;
}

DictValue StatusReply(bool running) {
  DictValue reply;
  reply.Set("running", running);
  if (!running) {
    reply.Set("signal", 9);
  }
  return reply;
}

FilePath NewSingletonPath() {
  std::string suffix = Uuid::GenerateRandomV4().AsLowercaseString();
  RemoveChars(suffix, "-", &suffix);
  return FilePath("/private/tmp").Append("cm-browser-" + suffix);
}

TEST(CmSpawnBroker, SingletonDirectoryMustBePrivateCanonicalAndPresent) {
  constexpr char kVariable[] = "CM_CHROMIUM_SINGLETON_DIR";
  ScopedEnvironmentVariableOverride absent(kVariable);
  EXPECT_FALSE(CmSingletonDirectory());
  const FilePath directory = NewSingletonPath();
  ASSERT_EQ(mkdir(directory.value().c_str(), 0700), 0);
  ScopedTempDir cleanup;
  ASSERT_TRUE(cleanup.Set(directory));
  ScopedEnvironmentVariableOverride setting(kVariable, directory.value());
  ASSERT_TRUE(CmSingletonDirectory());
  EXPECT_EQ(*CmSingletonDirectory(), directory);

  ASSERT_TRUE(SetPosixFilePermissions(directory, 0755));
  EXPECT_FALSE(CmSingletonDirectory());
  ASSERT_TRUE(SetPosixFilePermissions(directory, 0700));
  EXPECT_EQ(*CmSingletonDirectory(), directory);

  const FilePath alias = NewSingletonPath();
  ASSERT_TRUE(CreateSymbolicLink(directory, alias));
  ASSERT_TRUE(setting.GetEnv()->SetVar(kVariable, alias.value()));
  EXPECT_FALSE(CmSingletonDirectory());
  EXPECT_TRUE(DeleteFile(alias));

  for (const auto& invalid : {
           NewSingletonPath().value(),
           std::string("/private/tmp/cm-browser-short"),
           std::string("/private/tmp/cm-browser-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"),
           directory.Append("child").value(),
           FilePath("/tmp").Append(directory.BaseName()).value()}) {
    ASSERT_TRUE(setting.GetEnv()->SetVar(kVariable, invalid));
    EXPECT_FALSE(CmSingletonDirectory());
  }
}

TEST(CmSpawnBroker, TransfersRightsPreservesIdentityAndFailsClosedOnBadResponse) {
  ScopedTempDir fixture;
  ASSERT_TRUE(fixture.CreateUniqueTempDir());
  const FilePath helper_root = MakeAbsoluteFilePath(fixture.GetPath()).Append("Helpers");
  const std::string helper_name = "Chromium Helper";
  FilePath helper;
  for (std::string_view suffix : {"", " (Renderer)", " (GPU)"}) {
    const std::string name = helper_name + std::string(suffix);
    const FilePath path = helper_root.Append(name + ".app").Append("Contents").Append("MacOS").Append(name);
    ASSERT_TRUE(CreateDirectory(path.DirName()));
    ASSERT_TRUE(WriteFile(path, "fixture"));
    if (suffix == " (Renderer)") {
      helper = path;
    }
  }
  const std::vector<std::string> arguments{helper.value(), "--type=renderer"};
  int pair[2];
  ASSERT_EQ(socketpair(AF_UNIX, SOCK_STREAM, 0, pair), 0);
  ScopedFD server(pair[0]);
  ScopedFD client(pair[1]);
  ScopedFD copied_endpoint(dup(client.get()));
  ASSERT_TRUE(copied_endpoint.is_valid());
  ScopedFD unexpected(open("/dev/null", O_RDONLY | O_CLOEXEC));
  ASSERT_TRUE(unexpected.is_valid());
  timeval receive_timeout{5, 0};
  ASSERT_EQ(setsockopt(server.get(), SOL_SOCKET, SO_RCVTIMEO,
                       &receive_timeout, sizeof(receive_timeout)), 0);
  constexpr int kPid = 1000000;
  const std::string original_token(32, 'a');
  const std::string reused_token(32, 'b');
  const EnvironmentMap expected_environment{
      {"HOME", fixture.GetPath().value()},
      {"TMPDIR", fixture.GetPath().Append("tmp").value()},
      {"PATH", "/usr/bin:/bin"}, {"LANG", "en_US.UTF-8"},
      {"LC_CTYPE", "en_US.UTF-8"}, {"MallocNanoZone", "0"},
      {"OS_ACTIVITY_MODE", "disable"},
      {"MACH_PORT_RENDEZVOUS_PEER_VALDATION", "1"}};
  std::jthread broker([&] {
    auto spawn = ReadRequest(server.get());
    EXPECT_EQ(*spawn.body.FindString("op"), "spawn");
    EXPECT_EQ(spawn.body.FindInt("id"), 1);
    EXPECT_EQ(spawn.body.FindList("argv")->front().GetString(), helper.value());
    ASSERT_TRUE(spawn.body.FindList("fd_map"));
    EnvironmentMap actual_environment;
    for (const auto& variable : *spawn.body.FindList("env")) {
      const std::string& entry = variable.GetString();
      const size_t separator = entry.find('=');
      ASSERT_NE(separator, std::string::npos);
      EXPECT_TRUE(actual_environment.emplace(entry.substr(0, separator),
                                            entry.substr(separator + 1)).second);
    }
    EXPECT_EQ(actual_environment, expected_environment);
    EXPECT_EQ(spawn.fds.size(), 4u);
    EXPECT_EQ(spawn.body.FindList("fd_map")->size(), 4u);
    char marker = 0;
    EXPECT_EQ(read(spawn.fds[0].get(), &marker, 1), 1);
    EXPECT_EQ(marker, 'x');
    spawn.fds.clear();
    Reply(server.get(), spawn.body, ChildReply(kPid, original_token));

    for (const auto& [operation, running] :
         {std::pair{"status", true}, std::pair{"terminate", false},
          std::pair{"status", false}, std::pair{"status", false}}) {
      auto request = ReadRequest(server.get());
      EXPECT_EQ(*request.body.FindString("op"), operation);
      EXPECT_EQ(*request.body.FindString("token"), original_token);
      EXPECT_TRUE(request.fds.empty());
      Reply(server.get(), request.body, StatusReply(running));
    }

    auto reused = ReadRequest(server.get());
    reused.fds.clear();
    Reply(server.get(), reused.body, ChildReply(kPid, reused_token));
    auto reject_reused = ReadRequest(server.get());
    EXPECT_EQ(*reject_reused.body.FindString("op"), "terminate");
    EXPECT_EQ(*reject_reused.body.FindString("token"), reused_token);
    Reply(server.get(), reject_reused.body, StatusReply(false));

    auto malformed = ReadRequest(server.get());
    malformed.fds.clear();
    Reply(server.get(), malformed.body, ChildReply(kPid + 1, reused_token), true, unexpected.get());
    char byte;
    EXPECT_EQ(recv(server.get(), &byte, 1, 0), 0);
  });

  ASSERT_TRUE(InitializeCmSpawnBroker(std::move(client), helper_root, helper_name));
  ASSERT_EQ(setenv("CM_CHROMIUM_MANAGED_BROWSER", "1", 1), 0);
  ASSERT_EQ(setenv("CM_CHROMIUM_SINGLETON_DIR", "/private/tmp/cm-browser-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", 1), 0);
  EXPECT_FALSE(LaunchProcess(std::vector<std::string>{"/usr/bin/profiles", "status"}, LaunchOptions()).IsValid());
  const FilePath outside = fixture.GetPath().Append("Outside").Append(helper.BaseName());
  ASSERT_TRUE(CreateDirectory(outside.DirName()));
  ASSERT_TRUE(WriteFile(outside, "outside"));
  EXPECT_FALSE(LaunchProcess(std::vector<std::string>{outside.value()}, LaunchOptions()).IsValid());
  const FilePath alias = fixture.GetPath().Append("Alias").Append(helper.BaseName());
  ASSERT_TRUE(CreateDirectory(alias.DirName()));
  ASSERT_TRUE(CreateSymbolicLink(helper, alias));
  EXPECT_FALSE(LaunchProcess(std::vector<std::string>{alias.value()}, LaunchOptions()).IsValid());
  ASSERT_TRUE(DeleteFile(helper));
  ASSERT_TRUE(CreateSymbolicLink(outside, helper));
  EXPECT_FALSE(LaunchProcess(arguments, LaunchOptions()).IsValid());
  ASSERT_TRUE(DeleteFile(helper));
  ASSERT_TRUE(WriteFile(helper, "fixture"));
  LaunchOptions forbidden;
  forbidden.fds_to_remap.emplace_back(copied_endpoint.get(), 19);
  EXPECT_FALSE(LaunchProcess(std::vector<std::string>{"/usr/bin/true"}, forbidden).IsValid());
  int pipe_fds[2];
  ASSERT_EQ(pipe(pipe_fds), 0);
  ScopedFD read_end(pipe_fds[0]);
  ScopedFD write_end(pipe_fds[1]);
  ASSERT_EQ(write(write_end.get(), "x", 1), 1);
  LaunchOptions options;
  options.environment = expected_environment;
  options.environment["__CF_USER_TEXT_ENCODING"] = "0x1F5:0x0:0x0";
  options.environment["CM_SPAWN_TEST_UNEXPECTED"] = std::string(17000, 'x');
  options.environment["CM_CHROMIUM_PARENT_PID"] = "999999";
  options.environment["HOME_EXTRA"] = "/tmp/untrusted";
  options.fds_to_remap.emplace_back(read_end.get(), 17);
  Process child = LaunchProcess(arguments, options);
  ASSERT_TRUE(child.IsValid());
  EXPECT_EQ(child.Pid(), kPid);
  Process duplicate = child.Duplicate();
  EXPECT_FALSE(duplicate.WaitForExitWithTimeout(TimeDelta(), nullptr));
  EXPECT_TRUE(duplicate.Terminate(Process::kResultCodeKilledBadMessage, false));
  int exit_code = 0;
  EXPECT_TRUE(child.WaitForExitWithTimeout(TimeDelta(), &exit_code));
  EXPECT_EQ(exit_code, -1);
  EXPECT_EQ(GetTerminationStatus(child.Handle(), &exit_code), TERMINATION_STATUS_PROCESS_WAS_KILLED);
  EXPECT_FALSE(LaunchProcess(arguments, options).IsValid());
  EXPECT_EQ(CmBrokerToken(kPid), original_token);
  const int open_before = CountOpenDescriptors();
  EXPECT_FALSE(LaunchProcess(arguments, options).IsValid());
  EXPECT_FALSE(LaunchProcess(arguments, options).IsValid());
  EXPECT_FALSE(LaunchProcess(std::vector<std::string>{"/usr/bin/true"}, options).IsValid());
  EXPECT_TRUE(IsCmSpawnBrokerEnabled());
  broker.join();
  EXPECT_LE(CountOpenDescriptors(), open_before);
}
}  // namespace
}  // namespace base
'''
