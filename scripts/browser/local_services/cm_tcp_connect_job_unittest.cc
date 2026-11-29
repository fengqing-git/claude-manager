// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include <memory>
#include <optional>
#include <set>
#include <string>
#include <string_view>
#include <variant>
#include <vector>

#include "base/memory/raw_ptr.h"
#include "base/test/scoped_feature_list.h"
#include "base/test/task_environment.h"
#include "net/base/cm_local_service_policy.h"
#include "net/base/features.h"
#include "net/base/host_port_pair.h"
#include "net/base/ip_address.h"
#include "net/base/net_errors.h"
#include "net/base/network_anonymization_key.h"
#include "net/base/schemeful_site.h"
#include "net/log/net_log.h"
#include "net/socket/connect_job.h"
#include "net/socket/socket_tag.h"
#include "net/socket/tcp_connect_job.h"
#include "services/network/cm_broker_test_support.h"
#include "services/network/cm_client_socket_factory.h"
#include "testing/gtest/include/gtest/gtest.h"
#include "url/gurl.h"
#include "url/scheme_host_port.h"

namespace network::cm {
namespace {

class ConnectDelegate final : public net::ConnectJob::Delegate {
 public:
  void OnConnectJobComplete(int error, net::ConnectJob*) override {
    result = error;
  }
  void OnNeedsProxyAuth(const net::HttpResponseInfo&,
                        net::HttpAuthController*,
                        base::OnceClosure,
                        net::ConnectJob*) override {
    ADD_FAILURE() << "The owned TCP job unexpectedly requested proxy auth";
  }

  std::optional<int> result;
};

class CmTcpConnectJobTest : public testing::Test {
 protected:
  void SetUp() override {
    features_.InitAndEnableFeature(net::features::kHappyEyeballsV2);
    auto channel = std::make_unique<FakeBrokerChannel>();
    channel_ = channel.get();
    client_ = BrokerClient::CreateWithChannel(std::move(channel));
    auto& policy = net::cm_local_services::CurrentPolicy();
    ASSERT_TRUE(policy.Apply({policy.Read().revision + 1, {3000}, {3000}}));
  }

  void TearDown() override { net::cm_local_services::CurrentPolicy().Revoke(); }

  net::CommonConnectJobParams CommonParams(ClientSocketFactory* factory) {
    return net::CommonConnectJobParams(
        factory, nullptr, nullptr, nullptr, nullptr, nullptr, nullptr, nullptr,
        nullptr, nullptr, nullptr, nullptr, net::NetLog::Get(), nullptr,
        nullptr, nullptr, nullptr, nullptr, nullptr);
  }

  std::unique_ptr<net::TcpConnectJob> Job(
      const net::CommonConnectJobParams* common,
      net::TransportSocketParams::Endpoint destination,
      const net::NetworkAnonymizationKey& key,
      net::IPEndPoint endpoint,
      ConnectDelegate* delegate,
      net::handles::NetworkHandle target =
          net::handles::kInvalidNetworkHandle) {
    auto params = base::MakeRefCounted<net::TransportSocketParams>(
        std::move(destination), key, net::SecureDnsPolicy::kAllow, target,
        net::OnHostResolutionCallback(), base::flat_set<std::string>());
    net::ServiceEndpoint service_endpoint;
    service_endpoint.ipv4_endpoints.push_back(std::move(endpoint));
    return std::make_unique<net::TcpConnectJob>(
        net::DEFAULT_PRIORITY, net::SocketTag(), common, params, delegate,
        nullptr,
        net::TcpConnectJob::ServiceEndpointOverride(std::move(service_endpoint),
                                                    std::set<std::string>()));
  }

  base::test::TaskEnvironment tasks_;
  base::test::ScopedFeatureList features_;
  scoped_refptr<BrokerClient> client_;
  raw_ptr<FakeBrokerChannel> channel_ = nullptr;
};

TEST_F(CmTcpConnectJobTest,
       HappyEyeballsV2PreservesLocalNamespacesAndRevision) {
  ClientSocketFactory factory(client_);
  auto common = CommonParams(&factory);
  const auto key = net::NetworkAnonymizationKey::CreateSameSite(
      net::SchemefulSite(GURL("http://localhost:3000")));
  for (const char* host : {"host.cm.localhost", "localhost", "127.0.0.1"}) {
    for (const auto& destination :
         std::vector<net::TransportSocketParams::Endpoint>{
             net::HostPortPair(host, 3000),
             url::SchemeHostPort("http", host, 3000)}) {
      SCOPED_TRACE(host);
      ConnectDelegate delegate;
      auto job = Job(&common, destination, key,
                     net::IPEndPoint(net::IPAddress::IPv4Localhost(), 3000),
                     &delegate);
      const size_t first = channel_->frames.size();
      ASSERT_EQ(job->Connect(), net::ERR_IO_PENDING);
      ASSERT_GT(channel_->frames.size(), first);
      const auto request = channel_->RequestAt(first);
      ASSERT_TRUE(request.FindString("op"));
      EXPECT_EQ(*request.FindString("op"), "local_connect");
      ASSERT_TRUE(request.FindString("target"));
      EXPECT_EQ(
          *request.FindString("target"),
          std::string_view(host) == "host.cm.localhost" ? "host" : "guest");
      EXPECT_EQ(request.FindInt("port"), 3000);
      EXPECT_EQ(request.FindInt("policy_revision"),
                static_cast<int>(
                    net::cm_local_services::CurrentPolicy().Read().revision));
      EXPECT_FALSE(request.contains("ip"));
      channel_->Deliver(channel_->ReplyAt(first));
      tasks_.RunUntilIdle();
      ASSERT_TRUE(delegate.result.has_value());
      EXPECT_EQ(*delegate.result, net::OK);
      ASSERT_TRUE(job->socket());
    }
  }
}

TEST_F(CmTcpConnectJobTest, LocalChecksRemainFailClosedInTheModernConnector) {
  ClientSocketFactory factory(client_);
  auto common = CommonParams(&factory);
  const auto local_key = net::NetworkAnonymizationKey::CreateSameSite(
      net::SchemefulSite(GURL("http://localhost:3000")));
  const auto foreign_key = net::NetworkAnonymizationKey::CreateSameSite(
      net::SchemefulSite(GURL("https://external.invalid")));
  struct Case {
    const char* host;
    net::NetworkAnonymizationKey key;
    net::IPAddress address;
    uint16_t port;
    net::handles::NetworkHandle target;
  };
  for (const auto& item : std::vector<Case>{
           {"host.cm.localhost",
            {},
            net::IPAddress::IPv4Localhost(),
            3000,
            net::handles::kInvalidNetworkHandle},
           {"host.cm.localhost", foreign_key, net::IPAddress::IPv4Localhost(),
            3000, net::handles::kInvalidNetworkHandle},
           {"other.localhost", local_key, net::IPAddress::IPv4Localhost(), 3000,
            net::handles::kInvalidNetworkHandle},
           {"host.cm.localhost", local_key, net::IPAddress(93, 184, 216, 34),
            3000, net::handles::kInvalidNetworkHandle},
           {"host.cm.localhost", local_key, net::IPAddress::IPv4Localhost(),
            3001, net::handles::kInvalidNetworkHandle},
           {"host.cm.localhost", local_key, net::IPAddress::IPv4Localhost(),
            3000, 1}}) {
    ConnectDelegate delegate;
    auto job =
        Job(&common, net::HostPortPair(item.host, item.port), item.key,
            net::IPEndPoint(item.address, item.port), &delegate, item.target);
    const int result = job->Connect();
    EXPECT_LT(result, net::OK);
    EXPECT_NE(result, net::ERR_IO_PENDING);
    EXPECT_TRUE(channel_->frames.empty());
  }
}

TEST_F(CmTcpConnectJobTest, OrdinaryDestinationsKeepTheProxyRoute) {
  ClientSocketFactory factory(client_);
  auto common = CommonParams(&factory);
  const auto key = net::NetworkAnonymizationKey::CreateSameSite(
      net::SchemefulSite(GURL("http://external.invalid")));
  for (const auto& address :
       {net::IPAddress(93, 184, 216, 34), net::IPAddress::IPv4Localhost()}) {
    ConnectDelegate delegate;
    auto job =
        Job(&common, url::SchemeHostPort("http", "external.invalid", 3000), key,
            net::IPEndPoint(address, 3000), &delegate);
    const size_t first = channel_->frames.size();
    ASSERT_EQ(job->Connect(), net::ERR_IO_PENDING);
    const auto request = channel_->RequestAt(first);
    ASSERT_TRUE(request.FindString("op"));
    EXPECT_EQ(*request.FindString("op"), "connect");
    EXPECT_FALSE(request.contains("target"));
    EXPECT_EQ(*request.FindString("ip"), address.ToString());
    channel_->Deliver(channel_->ReplyAt(first));
    tasks_.RunUntilIdle();
    ASSERT_TRUE(delegate.result.has_value());
    EXPECT_EQ(*delegate.result, net::OK);
  }
}

}  // namespace
}  // namespace network::cm
