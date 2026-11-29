// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "services/network/cm_broker_client.h"

#include <limits>
#include <memory>
#include <vector>

#include "base/test/bind.h"
#include "base/memory/raw_ptr.h"
#include "base/test/task_environment.h"
#include "net/base/net_errors.h"
#include "services/network/cm_broker_test_support.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace network::cm {

class BrokerClientTest : public testing::Test {
 protected:
  void SetUp() override {
    auto channel = std::make_unique<FakeBrokerChannel>();
    channel_ = channel.get();
    client_ = BrokerClient::CreateWithChannel(std::move(channel));
  }
  void SetRequestCounter(uint64_t value) { client_->next_request_ = value; }
  void SetConnectionCounter(uint64_t value) { client_->next_connection_ = value; }
  base::test::TaskEnvironment tasks_;
  scoped_refptr<BrokerClient> client_;
  raw_ptr<FakeBrokerChannel> channel_ = nullptr;
};

TEST_F(BrokerClientTest, AcceptsFragmentedOutOfOrderReplies) {
  std::vector<int> completed;
  for (int index = 0; index < 2; ++index) {
    client_->Request(ResolveRequest(), base::BindLambdaForTesting(
        [&, index](int error, base::DictValue) {
          EXPECT_EQ(error, net::OK);
          completed.push_back(index);
        }));
  }
  channel_->Deliver(AddressReply(channel_, 1), 1);
  channel_->Deliver(AddressReply(channel_, 0), 3);
  EXPECT_EQ(completed, (std::vector<int>{1, 0}));
  EXPECT_TRUE(client_->is_connected());
}

TEST_F(BrokerClientTest, CancellationDropsOnlyItsCallback) {
  int completed = 0;
  const auto id = client_->Request(ResolveRequest(), base::BindLambdaForTesting(
      [&](int, base::DictValue) { ++completed; }));
  client_->Cancel(id);
  channel_->Deliver(AddressReply(channel_, 0));
  EXPECT_EQ(completed, 0);
  EXPECT_TRUE(client_->is_connected());
}

TEST_F(BrokerClientTest, DuplicateReplyClosesTheEndpointAndOtherPendingRequests) {
  int failure = 0;
  client_->Request(ResolveRequest(), base::BindLambdaForTesting(
      [](int error, base::DictValue) { EXPECT_EQ(error, net::OK); }));
  client_->Request(ResolveRequest(), base::BindLambdaForTesting(
      [&](int error, base::DictValue) { failure = error; }));
  auto first = AddressReply(channel_, 0);
  channel_->Deliver(first.Clone());
  channel_->Deliver(std::move(first));
  tasks_.RunUntilIdle();
  EXPECT_FALSE(client_->is_connected());
  EXPECT_TRUE(channel_->closed);
  EXPECT_EQ(failure, net::ERR_INVALID_RESPONSE);
}

TEST_F(BrokerClientTest, UnknownResponseIdDoesNotCompleteAnotherRequest) {
  int failure = 0;
  client_->Request(ResolveRequest(), base::BindLambdaForTesting(
      [&](int error, base::DictValue) { failure = error; }));
  auto reply = AddressReply(channel_, 0);
  SetUnsigned(reply, "id", 99);
  channel_->Deliver(std::move(reply));
  tasks_.RunUntilIdle();
  EXPECT_EQ(failure, net::ERR_INVALID_RESPONSE);
  EXPECT_FALSE(client_->is_connected());
}

TEST_F(BrokerClientTest, RejectsPendingOverflowWithoutConsumingAnId) {
  int overflow = 0;
  for (size_t index = 0; index < kMaxPending; ++index) {
    EXPECT_NE(client_->Request(ResolveRequest(), base::BindLambdaForTesting(
        [](int, base::DictValue) {})), 0u);
  }
  EXPECT_EQ(client_->Request(ResolveRequest(), base::BindLambdaForTesting(
      [&](int error, base::DictValue) { overflow = error; })), 0u);
  tasks_.RunUntilIdle();
  EXPECT_EQ(overflow, net::ERR_INSUFFICIENT_RESOURCES);
  EXPECT_EQ(channel_->frames.size(), kMaxPending);
  channel_->Deliver(AddressReply(channel_, 0));
  EXPECT_EQ(client_->Request(ResolveRequest(), base::BindLambdaForTesting(
      [](int, base::DictValue) {})), kMaxPending + 1);
}

TEST_F(BrokerClientTest, RequestIdsNeverWrapOrReuse) {
  SetRequestCounter(std::numeric_limits<uint32_t>::max());
  int failure = 0;
  EXPECT_EQ(client_->Request(ResolveRequest(), base::BindLambdaForTesting(
      [&](int error, base::DictValue) { failure = error; })),
      std::numeric_limits<uint32_t>::max());
  EXPECT_EQ(client_->Request(ResolveRequest(), base::BindLambdaForTesting(
      [](int, base::DictValue) {})), 0u);
  tasks_.RunUntilIdle();
  EXPECT_FALSE(client_->is_connected());
  EXPECT_EQ(channel_->frames.size(), 1u);
  EXPECT_EQ(failure, net::ERR_INSUFFICIENT_RESOURCES);
}

TEST_F(BrokerClientTest, ConnectionIdsAreBoundedAndNeverReusedAfterClose) {
  for (uint32_t id = 1; id <= kMaxConnections; ++id) {
    EXPECT_EQ(client_->AcquireConnection(), id);
  }
  EXPECT_EQ(client_->AcquireConnection(), 0u);
  client_->ReleaseConnection(1);
  channel_->Deliver(channel_->ReplyAt(0));
  EXPECT_EQ(client_->AcquireConnection(), kMaxConnections + 1);
}

TEST_F(BrokerClientTest, ConnectionCounterExhaustionClosesInsteadOfWrapping) {
  SetConnectionCounter(std::numeric_limits<uint32_t>::max());
  EXPECT_EQ(client_->AcquireConnection(), std::numeric_limits<uint32_t>::max());
  EXPECT_EQ(client_->AcquireConnection(), 0u);
  EXPECT_FALSE(client_->is_connected());
  EXPECT_TRUE(channel_->closed);
}

TEST_F(BrokerClientTest, EofFailsEveryPendingRequestWithoutInlineCallbacks) {
  std::vector<int> errors;
  for (int index = 0; index < 3; ++index) {
    client_->Request(ResolveRequest(), base::BindLambdaForTesting(
        [&](int error, base::DictValue) { errors.push_back(error); }));
  }
  channel_->End();
  EXPECT_TRUE(errors.empty());
  tasks_.RunUntilIdle();
  EXPECT_EQ(errors, (std::vector<int>(3, net::ERR_CONNECTION_CLOSED)));
  EXPECT_TRUE(channel_->closed);
}

TEST_F(BrokerClientTest, BrokenWriterClosesAllRequests) {
  channel_->may_send = false;
  int result = 0;
  client_->Request(ResolveRequest(), base::BindLambdaForTesting(
      [&](int error, base::DictValue) { result = error; }));
  tasks_.RunUntilIdle();
  EXPECT_FALSE(client_->is_connected());
  EXPECT_EQ(result, net::ERR_CONNECTION_CLOSED);
}

TEST_F(BrokerClientTest, MissingEndpointHasNoNetworkFallback) {
  auto client = BrokerClient::Create(mojo::PlatformHandle());
  EXPECT_FALSE(client->is_connected());
  int result = 0;
  EXPECT_EQ(client->Request(ResolveRequest(), base::BindLambdaForTesting(
      [&](int error, base::DictValue) { result = error; })), 0u);
  tasks_.RunUntilIdle();
  EXPECT_EQ(result, net::ERR_CONNECTION_CLOSED);
}

}  // namespace network::cm
