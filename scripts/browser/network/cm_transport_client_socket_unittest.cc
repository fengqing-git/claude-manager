// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "services/network/cm_transport_client_socket.h"

#include <algorithm>
#include <memory>
#include <string>

#include "base/base64.h"
#include "base/containers/span.h"
#include "base/memory/raw_ptr.h"
#include "base/test/bind.h"
#include "base/test/task_environment.h"
#include "net/base/host_port_pair.h"
#include "net/base/io_buffer.h"
#include "net/base/net_errors.h"
#include "net/base/network_anonymization_key.h"
#include "net/base/schemeful_site.h"
#include "net/http/http_network_session.h"
#include "net/socket/client_socket_pool_manager.h"
#include "net/socket/datagram_client_socket.h"
#include "net/socket/socket_performance_watcher.h"
#include "net/traffic_annotation/network_traffic_annotation_test_helper.h"
#include "services/network/cm_broker_test_support.h"
#include "services/network/cm_client_socket_factory.h"
#include "testing/gtest/include/gtest/gtest.h"
#include "url/gurl.h"

namespace network::cm {
namespace {

class CmTransportSocketTest : public testing::Test {
 protected:
  void SetUp() override {
    auto channel = std::make_unique<FakeBrokerChannel>();
    channel_ = channel.get();
    client_ = BrokerClient::CreateWithChannel(std::move(channel));
    net::IPAddress address;
    ASSERT_TRUE(address.AssignFromIPLiteral("93.184.215.14"));
    socket_ = std::make_unique<TransportClientSocket>(
        client_, net::AddressList(net::IPEndPoint(address, 443)), nullptr);
  }
  void Connect() {
    auto result = std::make_shared<int>(net::ERR_IO_PENDING);
    ASSERT_EQ(socket_->Connect(base::BindLambdaForTesting(
                  [result](int error) { *result = error; })),
              net::ERR_IO_PENDING);
    channel_->Deliver(channel_->ReplyAt(0));
    tasks_.RunUntilIdle();
    EXPECT_EQ(*result, net::OK);
  }
  base::test::TaskEnvironment tasks_{
      base::test::TaskEnvironment::TimeSource::MOCK_TIME};
  scoped_refptr<BrokerClient> client_;
  raw_ptr<FakeBrokerChannel> channel_ = nullptr;
  std::unique_ptr<TransportClientSocket> socket_;
};

TEST_F(CmTransportSocketTest, ConnectsOnlyThroughTheBrokerAndKeepsThePeer) {
  Connect();
  EXPECT_TRUE(socket_->IsConnected());
  EXPECT_TRUE(socket_->IsConnectedAndIdle());
  const auto request = channel_->RequestAt(0);
  ASSERT_TRUE(request.FindString("op"));
  EXPECT_EQ(*request.FindString("op"), "connect");
  EXPECT_EQ(*request.FindString("ip"), "93.184.215.14");
  EXPECT_EQ(request.FindInt("port"), 443);
  net::IPEndPoint peer;
  ASSERT_EQ(socket_->GetPeerAddress(&peer), net::OK);
  EXPECT_EQ(peer.address().ToString(), "93.184.215.14");
  EXPECT_EQ(socket_->GetNegotiatedProtocol(), net::NextProto::kProtoUnknown);
  const auto read = channel_->RequestAt(1);
  EXPECT_EQ(*read.FindString("op"), "read");
  EXPECT_EQ(read.FindInt("limit"), static_cast<int>(kMaxData));
  EXPECT_EQ(channel_->frames.size(), 2u);
}

TEST_F(CmTransportSocketTest, ReadsAndWritesPartialChunksWithoutChangingInput) {
  Connect();
  auto read = base::MakeRefCounted<net::IOBufferWithSize>(3);
  int read_count = -99;
  ASSERT_EQ(
      socket_->Read(read.get(), 3, base::BindLambdaForTesting([&](int value) {
                      read_count = value;
                    })),
      net::ERR_IO_PENDING);
  auto read_reply = channel_->ReplyAt(1);
  read_reply.Set("data", base::Base64Encode("abc"));
  channel_->Deliver(std::move(read_reply));
  EXPECT_EQ(read_count, 3);
  EXPECT_EQ(base::as_string_view(read->span()), "abc");
  EXPECT_EQ(socket_->GetTotalReceivedBytes(), 3);
  EXPECT_EQ(*channel_->RequestAt(2).FindString("op"), "read");
  auto write = base::MakeRefCounted<net::StringIOBuffer>("12345");
  int written = -99;
  ASSERT_EQ(socket_->Write(
                write.get(), 5,
                base::BindLambdaForTesting([&](int value) { written = value; }),
                TRAFFIC_ANNOTATION_FOR_TESTS),
            net::ERR_IO_PENDING);
  auto write_reply = channel_->ReplyAt(3);
  write_reply.Set("count", 2);
  channel_->Deliver(std::move(write_reply));
  EXPECT_EQ(written, 2);
  EXPECT_EQ(base::as_string_view(write->span()), "12345");
  EXPECT_TRUE(socket_->WasEverUsed());
}

TEST_F(CmTransportSocketTest,
       DisconnectCancelsCallbacksAndAcceptsLateResponses) {
  Connect();
  auto read = base::MakeRefCounted<net::IOBufferWithSize>(3);
  bool called = false;
  ASSERT_EQ(socket_->Read(read.get(), 3, base::BindLambdaForTesting([&](int) {
                            called = true;
                          })),
            net::ERR_IO_PENDING);
  socket_->Disconnect();
  auto late = channel_->ReplyAt(1);
  late.Set("data", base::Base64Encode("abc"));
  channel_->Deliver(std::move(late));
  channel_->Deliver(channel_->ReplyAt(2));
  tasks_.RunUntilIdle();
  EXPECT_FALSE(called);
  EXPECT_FALSE(socket_->IsConnected());
  EXPECT_TRUE(client_->is_connected());
  EXPECT_EQ(socket_->GetTotalReceivedBytes(), 0);
}

TEST_F(CmTransportSocketTest, LargeWritesReturnOnlyTheBoundedAcceptedChunk) {
  Connect();
  auto buffer = base::MakeRefCounted<net::IOBufferWithSize>(kMaxData + 1);
  std::ranges::fill(buffer->span(), 'a');
  int count = -1;
  ASSERT_EQ(socket_->Write(
                buffer.get(), kMaxData + 1,
                base::BindLambdaForTesting([&](int value) { count = value; }),
                TRAFFIC_ANNOTATION_FOR_TESTS),
            net::ERR_IO_PENDING);
  const auto request = channel_->RequestAt(2);
  std::string decoded;
  ASSERT_TRUE(base::Base64Decode(*request.FindString("data"), &decoded));
  EXPECT_EQ(decoded.size(), kMaxData);
  auto reply = channel_->ReplyAt(2);
  reply.Set("count", static_cast<int>(kMaxData));
  channel_->Deliver(std::move(reply));
  EXPECT_EQ(count, static_cast<int>(kMaxData));
}

TEST_F(CmTransportSocketTest, RejectsOversizedReadsBeforeWritingToTheBuffer) {
  ASSERT_EQ(socket_->SetReceiveBufferSize(3), net::OK);
  Connect();
  EXPECT_EQ(channel_->RequestAt(1).FindInt("limit"), 3);
  auto read = base::MakeRefCounted<net::StringIOBuffer>("zzz");
  int result = 0;
  ASSERT_EQ(socket_->Read(
                read.get(), 3,
                base::BindLambdaForTesting([&](int error) { result = error; })),
            net::ERR_IO_PENDING);
  auto reply = channel_->ReplyAt(1);
  reply.Set("data", base::Base64Encode("abcd"));
  channel_->Deliver(std::move(reply));
  tasks_.RunUntilIdle();
  EXPECT_EQ(result, net::ERR_INVALID_RESPONSE);
  EXPECT_EQ(base::as_string_view(read->span()), "zzz");
  EXPECT_FALSE(client_->is_connected());
}

TEST_F(CmTransportSocketTest, EmptyReadMarksEofAndReopenUsesANewConnectionId) {
  Connect();
  auto read = base::MakeRefCounted<net::IOBufferWithSize>(3);
  int result = -1;
  ASSERT_EQ(socket_->Read(
                read.get(), 3,
                base::BindLambdaForTesting([&](int count) { result = count; })),
            net::ERR_IO_PENDING);
  auto reply = channel_->ReplyAt(1);
  reply.Set("data", "");
  channel_->Deliver(std::move(reply));
  EXPECT_EQ(result, 0);
  EXPECT_FALSE(socket_->IsConnected());
  socket_->Disconnect();
  channel_->Deliver(channel_->ReplyAt(2));
  EXPECT_EQ(socket_->Connect(base::BindLambdaForTesting([](int) {})),
            net::ERR_IO_PENDING);
  EXPECT_EQ(ReadUnsigned(channel_->RequestAt(3).Find("connection")), 2u);
}

TEST_F(CmTransportSocketTest, AnIdleSocketNoticesThatThePeerClosed) {
  Connect();
  ASSERT_TRUE(socket_->IsConnectedAndIdle());
  auto reply = channel_->ReplyAt(1);
  reply.Set("data", "");
  channel_->Deliver(std::move(reply));
  EXPECT_FALSE(socket_->IsConnected());
  EXPECT_FALSE(socket_->IsConnectedAndIdle());
  EXPECT_EQ(channel_->frames.size(), 2u);
  auto read = base::MakeRefCounted<net::IOBufferWithSize>(3);
  EXPECT_EQ(
      socket_->Read(read.get(), 3, base::BindLambdaForTesting([](int) {})), 0);
}

TEST_F(CmTransportSocketTest, DataThatArrivesWhileIdleWaitsForTheNextRead) {
  Connect();
  auto reply = channel_->ReplyAt(1);
  reply.Set("data", base::Base64Encode("hello"));
  channel_->Deliver(std::move(reply));
  EXPECT_TRUE(socket_->IsConnected());
  EXPECT_FALSE(socket_->IsConnectedAndIdle());
  EXPECT_FALSE(socket_->WasEverUsed());
  EXPECT_EQ(channel_->frames.size(), 2u);
  auto first = base::MakeRefCounted<net::IOBufferWithSize>(3);
  EXPECT_EQ(socket_->Read(first.get(), 3,
                          base::BindLambdaForTesting([](int) { FAIL(); })),
            3);
  EXPECT_EQ(base::as_string_view(first->span()), "hel");
  EXPECT_EQ(channel_->frames.size(), 2u);
  auto second = base::MakeRefCounted<net::IOBufferWithSize>(8);
  EXPECT_EQ(socket_->Read(second.get(), 8,
                          base::BindLambdaForTesting([](int) { FAIL(); })),
            2);
  EXPECT_EQ(base::as_string_view(second->span().first(2u)), "lo");
  EXPECT_EQ(socket_->GetTotalReceivedBytes(), 5);
  ASSERT_EQ(channel_->frames.size(), 3u);
  EXPECT_EQ(*channel_->RequestAt(2).FindString("op"), "read");
  EXPECT_TRUE(socket_->IsConnectedAndIdle());
}

TEST_F(CmTransportSocketTest, ConnectWaitsForAReleasedBrokerConnection) {
  for (size_t index = 0; index < kMaxConnections; ++index) {
    ASSERT_NE(client_->AcquireConnection(), 0u);
  }
  int result = net::ERR_IO_PENDING;
  ASSERT_EQ(socket_->Connect(
                base::BindLambdaForTesting([&](int error) { result = error; })),
            net::ERR_IO_PENDING);
  tasks_.FastForwardBy(base::Seconds(1));
  EXPECT_TRUE(channel_->frames.empty());
  EXPECT_EQ(result, net::ERR_IO_PENDING);
  client_->ReleaseConnection(1);
  ASSERT_EQ(channel_->frames.size(), 1u);
  EXPECT_EQ(*channel_->RequestAt(0).FindString("op"), "close");
  channel_->Deliver(channel_->ReplyAt(0));
  tasks_.FastForwardBy(kConnectionRetryDelay);
  ASSERT_EQ(channel_->frames.size(), 2u);
  const auto connect = channel_->RequestAt(1);
  EXPECT_EQ(*connect.FindString("op"), "connect");
  EXPECT_EQ(ReadUnsigned(connect.Find("connection")), kMaxConnections + 1);
  channel_->Deliver(channel_->ReplyAt(1));
  EXPECT_EQ(result, net::OK);
  EXPECT_TRUE(socket_->IsConnected());
}

TEST_F(CmTransportSocketTest, AWaitingConnectFailsWhenTheBrokerCloses) {
  for (size_t index = 0; index < kMaxConnections; ++index) {
    ASSERT_NE(client_->AcquireConnection(), 0u);
  }
  int result = net::ERR_IO_PENDING;
  ASSERT_EQ(socket_->Connect(
                base::BindLambdaForTesting([&](int error) { result = error; })),
            net::ERR_IO_PENDING);
  channel_->End();
  tasks_.FastForwardBy(kConnectionRetryDelay);
  EXPECT_EQ(result, net::ERR_CONNECTION_CLOSED);
  EXPECT_TRUE(channel_->frames.empty());
}

TEST_F(CmTransportSocketTest, ADroppedWaiterLeavesTheReleasedConnection) {
  for (size_t index = 0; index < kMaxConnections; ++index) {
    ASSERT_NE(client_->AcquireConnection(), 0u);
  }
  net::IPAddress address;
  ASSERT_TRUE(address.AssignFromIPLiteral("93.184.215.15"));
  auto dropped = std::make_unique<TransportClientSocket>(
      client_, net::AddressList(net::IPEndPoint(address, 443)), nullptr);
  ASSERT_EQ(dropped->Connect(base::BindLambdaForTesting([](int) { FAIL(); })),
            net::ERR_IO_PENDING);
  int result = net::ERR_IO_PENDING;
  ASSERT_EQ(socket_->Connect(
                base::BindLambdaForTesting([&](int error) { result = error; })),
            net::ERR_IO_PENDING);
  dropped.reset();
  client_->ReleaseConnection(1);
  channel_->Deliver(channel_->ReplyAt(0));
  tasks_.FastForwardBy(kConnectionRetryDelay);
  ASSERT_EQ(channel_->frames.size(), 2u);
  EXPECT_EQ(*channel_->RequestAt(1).FindString("ip"), "93.184.215.14");
  channel_->Deliver(channel_->ReplyAt(1));
  EXPECT_EQ(result, net::OK);
}

TEST_F(CmTransportSocketTest, FactoryCapsChromiumPoolsBelowTheBrokerLimit) {
  using Pool = net::HttpNetworkSession::SocketPoolType;
  using Manager = net::ClientSocketPoolManager;
  ClientSocketFactory factory(client_);
  EXPECT_EQ(Manager::socket_soft_cap_per_pool(Pool::kNormal),
            kNormalPoolSockets);
  EXPECT_EQ(Manager::socket_soft_cap_per_pool(Pool::kWebSocket),
            kWebSocketPoolSockets);
  EXPECT_EQ(Manager::max_sockets_per_group(Pool::kWebSocket),
            kWebSocketPoolSockets);
  EXPECT_LE(Manager::max_sockets_per_group(Pool::kNormal), kNormalPoolSockets);
  EXPECT_LT(2 * (kNormalPoolSockets + kWebSocketPoolSockets), kMaxConnections);
}

TEST_F(CmTransportSocketTest,
       FactoryReturnsARejectedDatagramWithoutOpeningInet) {
  ClientSocketFactory factory(client_);
  auto datagram = factory.CreateDatagramClientSocket(
      net::DatagramSocket::DEFAULT_BIND, net::handles::kInvalidNetworkHandle,
      nullptr, net::NetLogSource());
  ASSERT_TRUE(datagram);
  net::IPAddress address;
  ASSERT_TRUE(address.AssignFromIPLiteral("93.184.215.14"));
  EXPECT_EQ(datagram->Connect(net::IPEndPoint(address, 443)),
            net::ERR_NETWORK_ACCESS_DENIED);
  EXPECT_TRUE(channel_->frames.empty());
}

TEST_F(CmTransportSocketTest,
       LocalFactoryPreservesNamespaceAndCapturedRevision) {
  namespace local = net::cm_local_services;
  auto& policy = local::CurrentPolicy();
  const auto revision = policy.Read().revision + 1;
  ASSERT_TRUE(policy.Apply({revision, {3000}, {3000}}));
  ClientSocketFactory factory(client_);
  const auto key = net::NetworkAnonymizationKey::CreateSameSite(
      net::SchemefulSite(GURL("http://localhost:3000")));
  auto socket = factory.CreateTransportClientSocketForDestination(
      net::HostPortPair("host.cm.localhost", 3000), key,
      net::AddressList(net::IPEndPoint(net::IPAddress::IPv4Localhost(), 3000)),
      net::handles::kInvalidNetworkHandle, nullptr, nullptr, nullptr,
      net::NetLogSource());
  int result = net::ERR_IO_PENDING;
  EXPECT_EQ(socket->Connect(
                base::BindLambdaForTesting([&](int error) { result = error; })),
            net::ERR_IO_PENDING);
  const auto request = channel_->RequestAt(0);
  EXPECT_EQ(*request.FindString("op"), "local_connect");
  EXPECT_EQ(*request.FindString("target"), "host");
  EXPECT_EQ(request.FindInt("port"), 3000);
  EXPECT_EQ(request.FindInt("policy_revision"), static_cast<int>(revision));
  EXPECT_FALSE(request.contains("ip"));
  channel_->Deliver(channel_->ReplyAt(0));
  EXPECT_EQ(result, net::OK);
  policy.Revoke();
}

TEST_F(CmTransportSocketTest, LocalFactoryRefusesExternalOrUnknownTopFrame) {
  auto& policy = net::cm_local_services::CurrentPolicy();
  ASSERT_TRUE(policy.Apply({policy.Read().revision + 1, {3000}, {3000}}));
  ClientSocketFactory factory(client_);
  for (const auto& key :
       {net::NetworkAnonymizationKey(),
        net::NetworkAnonymizationKey::CreateSameSite(
            net::SchemefulSite(GURL("https://external.invalid")))}) {
    auto socket = factory.CreateTransportClientSocketForDestination(
        net::HostPortPair("host.cm.localhost", 3000), key,
        net::AddressList(
            net::IPEndPoint(net::IPAddress::IPv4Localhost(), 3000)),
        net::handles::kInvalidNetworkHandle, nullptr, nullptr, nullptr,
        net::NetLogSource());
    EXPECT_EQ(socket->Connect(base::BindLambdaForTesting([](int) {})),
              net::ERR_NETWORK_ACCESS_DENIED);
  }
  EXPECT_TRUE(channel_->frames.empty());
  policy.Revoke();
}

TEST_F(CmTransportSocketTest,
       AnOldLocalSocketNeverAcquiresANewerPolicyRevision) {
  auto& policy = net::cm_local_services::CurrentPolicy();
  auto revision = policy.Read().revision + 1;
  ASSERT_TRUE(policy.Apply({revision, {3000}, {}}));
  ClientSocketFactory factory(client_);
  auto socket = factory.CreateTransportClientSocketForDestination(
      net::HostPortPair("localhost", 3000),
      net::NetworkAnonymizationKey::CreateSameSite(
          net::SchemefulSite(GURL("http://localhost:3000"))),
      net::AddressList(net::IPEndPoint(net::IPAddress::IPv4Localhost(), 3000)),
      net::handles::kInvalidNetworkHandle, nullptr, nullptr, nullptr,
      net::NetLogSource());
  ASSERT_TRUE(policy.Apply({++revision, {3000}, {}}));
  EXPECT_EQ(socket->Connect(base::BindLambdaForTesting([](int) {})),
            net::ERR_NETWORK_ACCESS_DENIED);
  EXPECT_TRUE(channel_->frames.empty());
  policy.Revoke();
}

}  // namespace
}  // namespace network::cm
