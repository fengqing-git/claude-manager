// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "services/network/cm_broker_channel.h"

#include <utility>

#include "base/functional/bind.h"
#include "base/run_loop.h"
#include "base/test/bind.h"
#include "base/test/task_environment.h"
#include "build/build_config.h"
#include "testing/gtest/include/gtest/gtest.h"

#if BUILDFLAG(IS_POSIX)
#include <sys/socket.h>
#include <unistd.h>
#include "base/files/scoped_file.h"
#include "base/posix/eintr_wrapper.h"
#endif

namespace network::cm {
namespace {

#if BUILDFLAG(IS_POSIX)
TEST(CmBrokerChannelTest, RejectsInetSocketsWithoutConnectingThem) {
  base::test::TaskEnvironment tasks;
  base::ScopedFD fd(socket(AF_INET, SOCK_STREAM, 0));
  ASSERT_TRUE(fd.is_valid());
  auto channel = CreatePlatformChannel(mojo::PlatformHandle(std::move(fd)));
  EXPECT_FALSE(channel->Start(base::BindLambdaForTesting([](std::string) {}),
                              base::BindRepeating([] {})));
}

TEST(CmBrokerChannelTest, ReadsOnlyTheInheritedConnectedUnixStream) {
  base::test::TaskEnvironment tasks;
  int pair[2];
  ASSERT_EQ(socketpair(AF_UNIX, SOCK_STREAM, 0, pair), 0);
  base::ScopedFD client(pair[0]);
  base::ScopedFD peer(pair[1]);
  auto channel = CreatePlatformChannel(mojo::PlatformHandle(std::move(client)));
  base::RunLoop loop;
  std::string received;
  ASSERT_TRUE(channel->Start(base::BindLambdaForTesting([&](std::string bytes) {
                              received.append(bytes);
                              if (received.size() == 4) {
                                loop.Quit();
                              }
                            }), base::BindRepeating([] {})));
  ASSERT_EQ(HANDLE_EINTR(write(peer.get(), "test", 4)), 4);
  loop.Run();
  EXPECT_EQ(received, "test");
  channel->Close();
}

TEST(CmBrokerChannelTest, PeerEofReportsFailureOnTheOwnerSequence) {
  base::test::TaskEnvironment tasks;
  int pair[2];
  ASSERT_EQ(socketpair(AF_UNIX, SOCK_STREAM, 0, pair), 0);
  base::ScopedFD client(pair[0]);
  base::ScopedFD peer(pair[1]);
  auto channel = CreatePlatformChannel(mojo::PlatformHandle(std::move(client)));
  base::RunLoop loop;
  bool ended = false;
  ASSERT_TRUE(channel->Start(base::BindLambdaForTesting([](std::string) {}),
                            base::BindLambdaForTesting([&] {
                              ended = true;
                              loop.Quit();
                            })));
  peer.reset();
  loop.Run();
  EXPECT_TRUE(ended);
  channel->Close();
}
#endif

}  // namespace
}  // namespace network::cm
