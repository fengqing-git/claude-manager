// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "services/network/cm_local_service_request.h"

#include <memory>

#include "base/json/json_reader.h"
#include "base/test/bind.h"
#include "base/test/task_environment.h"
#include "net/base/cm_local_service_url.h"
#include "net/base/isolation_info.h"
#include "net/base/network_handle.h"
#include "net/cookies/site_for_cookies.h"
#include "net/traffic_annotation/network_traffic_annotation_test_helper.h"
#include "net/url_request/url_request.h"
#include "net/url_request/url_request_context.h"
#include "net/url_request/url_request_context_builder.h"
#include "services/network/cm_broker_test_support.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace network::cm {
namespace {

class Delegate final : public net::URLRequest::Delegate {
 public:
  void OnReadCompleted(net::URLRequest*, int) override {}
};

class CmLocalServiceRequestTest : public testing::Test {
 protected:
  void SetUp() override {
    auto channel = std::make_unique<FakeBrokerChannel>();
    channel_ = channel.get();
    client_ = BrokerClient::CreateWithChannel(std::move(channel));
    context_ = net::URLRequestContextBuilder().Build();
    Apply({3000, 5173}, {3000});
  }

  void TearDown() override {
    net::cm_local_services::CurrentPolicy().Revoke();
    context_.reset();
    client_.reset();
    tasks_.RunUntilIdle();
  }

  void Apply(std::vector<uint16_t> guest, std::vector<uint16_t> host) {
    auto& policy = net::cm_local_services::CurrentPolicy();
    ASSERT_TRUE(policy.Apply({policy.Read().revision + 1, guest, host}));
  }

  std::unique_ptr<net::URLRequest> Request(const char* destination,
                                           const char* source,
                                           const char* top,
                                           bool navigation = false) {
    auto request = context_->CreateRequest(
        GURL(destination), net::DEFAULT_PRIORITY, &delegate_,
        TRAFFIC_ANNOTATION_FOR_TESTS, net::handles::kInvalidNetworkHandle);
    const auto origin = url::Origin::Create(GURL(source));
    const auto top_origin = url::Origin::Create(GURL(top));
    request->set_initiator(origin);
    request->set_isolation_info(net::IsolationInfo::Create(
        navigation ? net::IsolationInfo::RequestType::kMainFrame
                   : net::IsolationInfo::RequestType::kOther,
        top_origin,
        navigation ? url::Origin::Create(GURL(destination)) : origin,
        net::SiteForCookies::FromOrigin(top_origin)));
    return request;
  }

  base::DictValue LocalRequestAt(size_t index) {
    const auto& frame = channel_->frames.at(index);
    auto request = base::JSONReader::ReadDict(std::string_view(frame).substr(4),
                                              base::JSON_PARSE_RFC, 16);
    CHECK(request);
    return std::move(*request);
  }

  void ReplyAt(size_t index) {
    const auto request = LocalRequestAt(index);
    auto reply = base::DictValue().Set("v", 1).Set("ok", true);
    SetUnsigned(reply, "id", *ReadUnsigned(request.Find("id")));
    channel_->Deliver(std::move(reply));
  }

  base::test::TaskEnvironment tasks_{
      base::test::TaskEnvironment::MainThreadType::IO};
  Delegate delegate_;
  std::unique_ptr<net::URLRequestContext> context_;
  raw_ptr<FakeBrokerChannel> channel_ = nullptr;
  scoped_refptr<BrokerClient> client_;
};

TEST_F(CmLocalServiceRequestTest,
       RejectsForeignAndUnknownOriginsBeforeBrokerUse) {
  for (const auto source :
       {"https://external.invalid", "data:text/plain,opaque"}) {
    auto request = Request("http://localhost:3000", source, source);
    EXPECT_EQ(CheckLocalServiceRequest(request.get(), request->url(), false,
                                       client_, {}),
              net::ERR_NETWORK_ACCESS_DENIED);
  }
  auto unknown = context_->CreateRequest(
      GURL("http://localhost:3000"), net::DEFAULT_PRIORITY, &delegate_,
      TRAFFIC_ANNOTATION_FOR_TESTS, net::handles::kInvalidNetworkHandle);
  EXPECT_EQ(CheckLocalServiceRequest(unknown.get(), unknown->url(), false,
                                     client_, {}),
            net::ERR_NETWORK_ACCESS_DENIED);
  EXPECT_TRUE(channel_->frames.empty());
}

TEST_F(CmLocalServiceRequestTest,
       SendsExactLocalSourceAndChecksCurrentGrantAgain) {
  auto request = Request("http://host.cm.localhost:3000",
                         "http://localhost:5173", "http://localhost:5173");
  int result = net::ERR_IO_PENDING;
  EXPECT_EQ(CheckLocalServiceRequest(
                request.get(), request->url(), false, client_,
                base::BindLambdaForTesting([&](int error) { result = error; })),
            net::ERR_IO_PENDING);
  auto payload = LocalRequestAt(0);
  ASSERT_TRUE(payload.FindDict("destination"));
  EXPECT_EQ(*payload.FindDict("destination")->FindString("target"), "host");
  EXPECT_EQ(payload.FindDict("destination")->FindInt("port"), 3000);
  ASSERT_TRUE(payload.FindDict("source"));
  EXPECT_EQ(*payload.FindDict("source")->FindString("kind"), "local");
  Apply({3000}, {3000});
  ReplyAt(0);
  EXPECT_EQ(result, net::ERR_NETWORK_ACCESS_DENIED);
}

TEST_F(CmLocalServiceRequestTest,
       OnlyExplicitTrustedNavigationMayLeaveAPublicTabForLocal) {
  auto request = Request("http://localhost:3000", "https://external.invalid",
                         "http://localhost:3000", true);
  EXPECT_EQ(CheckLocalServiceRequest(request.get(), request->url(), false,
                                     client_, {}),
            net::ERR_NETWORK_ACCESS_DENIED);
  request->set_cm_local_browser_navigation(true);
  int result = net::ERR_IO_PENDING;
  EXPECT_EQ(CheckLocalServiceRequest(
                request.get(), request->url(), false, client_,
                base::BindLambdaForTesting([&](int error) { result = error; })),
            net::ERR_IO_PENDING);
  const auto payload = LocalRequestAt(0);
  ASSERT_TRUE(payload.FindDict("source"));
  EXPECT_EQ(payload.FindDict("source")->size(), 1u);
  EXPECT_EQ(*payload.FindDict("source")->FindString("kind"),
            "browser_navigation");
  ReplyAt(0);
  EXPECT_EQ(result, net::OK);
}

TEST_F(CmLocalServiceRequestTest,
       DestructionAndEndpointEofCannotResumeARequest) {
  auto request = Request("http://localhost:3000", "http://localhost:3000",
                         "http://localhost:3000");
  bool called = false;
  EXPECT_EQ(CheckLocalServiceRequest(
                request.get(), request->url(), false, client_,
                base::BindLambdaForTesting([&](int) { called = true; })),
            net::ERR_IO_PENDING);
  request.reset();
  ReplyAt(0);
  tasks_.RunUntilIdle();
  EXPECT_FALSE(called);
  request = Request("http://localhost:3000", "http://localhost:3000",
                    "http://localhost:3000");
  int result = net::ERR_IO_PENDING;
  EXPECT_EQ(CheckLocalServiceRequest(
                request.get(), request->url(), false, client_,
                base::BindLambdaForTesting([&](int error) { result = error; })),
            net::ERR_IO_PENDING);
  channel_->End();
  tasks_.RunUntilIdle();
  EXPECT_LT(result, 0);
  EXPECT_NE(result, net::ERR_IO_PENDING);
}

TEST_F(CmLocalServiceRequestTest, ExternalDestinationsKeepTheOrdinaryRoute) {
  auto request = Request("https://external.invalid", "https://external.invalid",
                         "https://external.invalid");
  EXPECT_EQ(CheckLocalServiceRequest(request.get(), request->url(), false,
                                     client_, {}),
            net::OK);
  EXPECT_TRUE(channel_->frames.empty());
}

TEST_F(CmLocalServiceRequestTest,
       ADelayedBrokerReplyCannotReviveAfterReenable) {
  auto request = Request("http://host.cm.localhost:3000",
                         "http://localhost:5173", "http://localhost:5173");
  int result = net::ERR_IO_PENDING;
  ASSERT_EQ(CheckLocalServiceRequest(
                request.get(), request->url(), false, client_,
                base::BindLambdaForTesting([&](int error) { result = error; })),
            net::ERR_IO_PENDING);
  Apply({3000}, {3000});
  Apply({3000, 5173}, {3000});
  ReplyAt(0);
  EXPECT_EQ(result, net::ERR_NETWORK_ACCESS_DENIED);
  request = Request("http://host.cm.localhost:3000", "http://localhost:5173",
                    "http://localhost:5173");
  ASSERT_EQ(CheckLocalServiceRequest(
                request.get(), request->url(), false, client_,
                base::BindLambdaForTesting([&](int error) { result = error; })),
            net::ERR_IO_PENDING);
  ReplyAt(1);
  EXPECT_EQ(result, net::OK);
}

TEST_F(CmLocalServiceRequestTest, UnrelatedLocalRuleChangesFencePendingChecks) {
  auto request = Request("http://host.cm.localhost:3000",
                         "http://localhost:3000", "http://localhost:3000");
  int result = net::ERR_IO_PENDING;
  ASSERT_EQ(CheckLocalServiceRequest(
                request.get(), request->url(), false, client_,
                base::BindLambdaForTesting([&](int error) { result = error; })),
            net::ERR_IO_PENDING);
  Apply({3000}, {3000});
  ASSERT_TRUE(LocalServiceRequestAllowed(*request, false));
  ReplyAt(0);
  EXPECT_EQ(result, net::ERR_NETWORK_ACCESS_DENIED);
}

}  // namespace
}  // namespace network::cm
