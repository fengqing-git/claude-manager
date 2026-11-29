// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "content/common/service_worker/cm_local_service_body_relay.h"

#include <array>
#include <optional>
#include <vector>

#include "base/run_loop.h"
#include "base/test/bind.h"
#include "base/test/task_environment.h"
#include "mojo/core/embedder/embedder.h"
#include "net/base/net_errors.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace content {
namespace {

class CmLocalBodyRelayTest : public testing::Test {
 public:
  static void SetUpTestSuite() { mojo::core::Init(); }
};

TEST_F(CmLocalBodyRelayTest, SuccessWaitsForTheActualInputEof) {
  base::test::SingleThreadTaskEnvironment environment;
  mojo::ScopedDataPipeProducerHandle producer;
  mojo::ScopedDataPipeConsumerHandle input;
  ASSERT_EQ(mojo::CreateDataPipe(4096u, producer, input), MOJO_RESULT_OK);
  std::array<uint8_t, 32> bytes;
  bytes.fill(0x6b);
  size_t written = 0;
  ASSERT_EQ(
      producer->WriteData(bytes, MOJO_WRITE_DATA_FLAG_ALL_OR_NONE, written),
      MOJO_RESULT_OK);
  bool complete = false;
  CmLocalBodyRelay relay(std::move(input),
                         base::BindRepeating([] { return true; }),
                         base::BindLambdaForTesting([&](int error) {
                           EXPECT_EQ(error, net::OK);
                           complete = true;
                         }));
  ASSERT_TRUE(relay.valid());
  auto output = relay.TakeConsumer();
  relay.Start();
  base::RunLoop().RunUntilIdle();
  EXPECT_FALSE(complete);
  producer.reset();
  base::RunLoop().RunUntilIdle();
  EXPECT_TRUE(complete);
  EXPECT_TRUE(relay.eof());
  std::array<uint8_t, 32> read;
  size_t received = 0;
  EXPECT_EQ(output->ReadData(MOJO_READ_DATA_FLAG_NONE, read, received),
            MOJO_RESULT_OK);
  EXPECT_EQ(received, bytes.size());
  EXPECT_EQ(read, bytes);
}

TEST_F(CmLocalBodyRelayTest,
       PausedReaderHasBoundedBackpressureAndRevokeIsAnError) {
  base::test::SingleThreadTaskEnvironment environment;
  mojo::ScopedDataPipeProducerHandle producer;
  mojo::ScopedDataPipeConsumerHandle input;
  ASSERT_EQ(mojo::CreateDataPipe(256u * 1024, producer, input), MOJO_RESULT_OK);
  std::vector<uint8_t> bytes(192 * 1024, 0x75);
  size_t written = 0;
  ASSERT_EQ(
      producer->WriteData(bytes, MOJO_WRITE_DATA_FLAG_ALL_OR_NONE, written),
      MOJO_RESULT_OK);
  bool allowed = true;
  std::optional<int> complete;
  CmLocalBodyRelay relay(
      std::move(input), base::BindLambdaForTesting([&] { return allowed; }),
      base::BindLambdaForTesting([&](int error) { complete = error; }));
  auto output = relay.TakeConsumer();
  relay.Start();
  producer.reset();
  base::RunLoop().RunUntilIdle();
  EXPECT_FALSE(complete.has_value());
  EXPECT_FALSE(relay.eof());
  base::span<const uint8_t> available;
  ASSERT_EQ(output->BeginReadData(MOJO_BEGIN_READ_DATA_FLAG_NONE, available),
            MOJO_RESULT_OK);
  EXPECT_LE(available.size(), 64u * 1024);
  allowed = false;
  ASSERT_EQ(output->EndReadData(available.size()), MOJO_RESULT_OK);
  base::RunLoop().RunUntilIdle();
  ASSERT_TRUE(complete.has_value());
  EXPECT_EQ(*complete, net::ERR_NETWORK_ACCESS_DENIED);
  EXPECT_FALSE(relay.eof());
}

TEST_F(CmLocalBodyRelayTest,
       ExplicitCancelClosesInputWithoutSuccessCompletion) {
  base::test::SingleThreadTaskEnvironment environment;
  mojo::ScopedDataPipeProducerHandle producer;
  mojo::ScopedDataPipeConsumerHandle input;
  ASSERT_EQ(mojo::CreateDataPipe(4096u, producer, input), MOJO_RESULT_OK);
  bool complete = false;
  CmLocalBodyRelay relay(
      std::move(input), base::BindRepeating([] { return true; }),
      base::BindLambdaForTesting([&](int) { complete = true; }));
  auto output = relay.TakeConsumer();
  relay.Start();
  relay.Cancel();
  base::RunLoop().RunUntilIdle();
  EXPECT_FALSE(complete);
  const std::array<uint8_t, 1> byte{1};
  size_t written = 0;
  EXPECT_EQ(producer->WriteData(byte, MOJO_WRITE_DATA_FLAG_NONE, written),
            MOJO_RESULT_FAILED_PRECONDITION);
  std::array<uint8_t, 1> read;
  size_t received = 0;
  EXPECT_EQ(output->ReadData(MOJO_READ_DATA_FLAG_NONE, read, received),
            MOJO_RESULT_FAILED_PRECONDITION);
}

}  // namespace
}  // namespace content
