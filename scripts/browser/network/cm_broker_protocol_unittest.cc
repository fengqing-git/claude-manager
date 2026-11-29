// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "services/network/cm_broker_protocol.h"

#include <limits>
#include <string>
#include <utility>
#include <vector>

#include "base/base64.h"
#include "base/json/json_reader.h"
#include "net/base/net_errors.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace network::cm {
namespace {

TEST(CmBrokerProtocolTest, SplitsFramesAcrossEveryByteAndCombinesReplies) {
  base::DictValue reply;
  reply.Set("v", 1);
  SetUnsigned(reply, "id", 1);
  reply.Set("ok", true);
  const auto frame = EncodeFrame(reply);
  ASSERT_TRUE(frame);
  FrameDecoder decoder;
  std::vector<base::DictValue> decoded;
  for (char byte : *frame) {
    ASSERT_TRUE(decoder.Push(std::string(1, byte), &decoded));
  }
  ASSERT_EQ(decoded.size(), 1u);
  EXPECT_EQ(ReadUnsigned(decoded[0].Find("id")), 1u);
  EXPECT_TRUE(decoder.Push(*frame + *frame, &decoded));
  EXPECT_EQ(decoded.size(), 3u);
}

TEST(CmBrokerProtocolTest, RejectsZeroOversizedAndNonDictionaryFrames) {
  for (const std::string& bytes :
       {std::string(4, '\0'), std::string("\x00\x01\x00\x01", 4),
        std::string("\x00\x00\x00\x02[]", 6),
        std::string("\x00\x00\x00\x01\xff", 5)}) {
    FrameDecoder decoder;
    std::vector<base::DictValue> messages;
    EXPECT_FALSE(decoder.Push(bytes, &messages));
  }
}

TEST(CmBrokerProtocolTest,
     RejectsDuplicateOrEscapedKeysBeforeDictionaryParsing) {
  for (const std::string json :
       {R"({"v":1,"id":1,"ok":true,"id":2})",
        R"({"v":1,"\u0069d":1,"ok":true})",
        R"({"v":1,"id":1,"ok":true,"addresses":["\u0031.2.3.4"]})",
        R"({"v":1,"id":1,"ok":true,"addresses":[{}]})",
        R"({"v":1,"id":NaN,"ok":true})"}) {
    const auto length = static_cast<uint32_t>(json.size());
    std::string frame(4, '\0');
    for (size_t index = 0; index < 4; ++index) {
      frame[index] = static_cast<char>((length >> (24 - index * 8)) & 0xff);
    }
    frame.append(json);
    FrameDecoder decoder;
    std::vector<base::DictValue> messages;
    EXPECT_FALSE(decoder.Push(frame, &messages));
  }
}

TEST(CmBrokerProtocolTest, SerializesFullUint32AsIntegerWithoutRounding) {
  base::DictValue value;
  SetUnsigned(value, "id", std::numeric_limits<uint32_t>::max());
  const auto frame = EncodeFrame(value);
  ASSERT_TRUE(frame);
  EXPECT_NE(frame->find("4294967295"), std::string::npos);
  EXPECT_EQ(frame->find("4294967295.0"), std::string::npos);
  const auto parsed =
      base::JSONReader::ReadDict(frame->substr(4), base::JSON_PARSE_RFC);
  ASSERT_TRUE(parsed);
  EXPECT_EQ(ReadUnsigned(parsed->Find("id")),
            std::numeric_limits<uint32_t>::max());
}

TEST(CmBrokerProtocolTest, RejectsInvalidUnsignedValues) {
  for (const double number : {0.0, -1.0, 1.5, 4294967296.0}) {
    base::Value value(number);
    EXPECT_FALSE(ReadUnsigned(&value));
  }
}

TEST(CmBrokerProtocolTest, RejectsIpv6AndUnrecognizedRequestFields) {
  base::DictValue request;
  request.Set("op", "connect");
  SetUnsigned(request, "connection", 1);
  request.Set("ip", "::1");
  request.Set("port", 443);
  EXPECT_FALSE(InspectRequest(request));
  request.Set("ip", "93.184.215.14");
  EXPECT_TRUE(InspectRequest(request));
  request.Set("account", "other-account");
  EXPECT_FALSE(InspectRequest(request));
}

TEST(CmBrokerProtocolTest, RejectsInvalidAndOversizedBase64) {
  base::DictValue reply;
  reply.Set("v", 1);
  SetUnsigned(reply, "id", 1);
  reply.Set("ok", true);
  reply.Set("data", "not base64");
  int error = 1;
  EXPECT_FALSE(ValidateReply(reply, ReplySpec{"read", 3}, &error));
  reply.Set("data", base::Base64Encode("abcd"));
  EXPECT_FALSE(ValidateReply(reply, ReplySpec{"read", 3}, &error));
  reply.Set("data", "");
  EXPECT_TRUE(ValidateReply(reply, ReplySpec{"read", 3}, &error));
  EXPECT_EQ(error, net::OK);
}

TEST(CmBrokerProtocolTest, RejectsWriteCountsOutsideTheActualWrite) {
  base::DictValue reply;
  reply.Set("v", 1);
  SetUnsigned(reply, "id", 1);
  reply.Set("ok", true);
  int error = 0;
  for (const int count : {0, -1, 4}) {
    reply.Set("count", count);
    EXPECT_FALSE(ValidateReply(reply, ReplySpec{"write", 3}, &error));
  }
  reply.Set("count", 2);
  EXPECT_TRUE(ValidateReply(reply, ReplySpec{"write", 3}, &error));
}

TEST(CmBrokerProtocolTest, AcceptsOnlyTheBoundedErrorVocabulary) {
  base::DictValue reply;
  reply.Set("v", 1);
  SetUnsigned(reply, "id", 1);
  reply.Set("ok", false);
  const std::pair<const char*, int> kVocabulary[] = {
      {"unavailable", net::ERR_PROXY_CONNECTION_FAILED},
      {"rejected", net::ERR_NETWORK_ACCESS_DENIED},
      {"lan_off", net::ERR_BLOCKED_BY_LOCAL_NETWORK_ACCESS_CHECKS},
      {"refused", net::ERR_CONNECTION_REFUSED},
      {"unreachable", net::ERR_ADDRESS_UNREACHABLE},
      {"timeout", net::ERR_TIMED_OUT},
      {"closed", net::ERR_CONNECTION_CLOSED},
      {"invalid", net::ERR_INVALID_ARGUMENT},
  };
  for (const char* operation : {"connect", "resolve"}) {
    for (const auto& [name, expected] : kVocabulary) {
      int error = 0;
      reply.Set("error", name);
      EXPECT_TRUE(ValidateReply(reply, ReplySpec{operation, 0}, &error))
          << operation << " " << name;
      EXPECT_EQ(error, expected) << operation << " " << name;
    }
  }
  EXPECT_EQ(net::ERR_BLOCKED_BY_LOCAL_NETWORK_ACCESS_CHECKS, -385);
  for (const char* name :
       {"unavailable: private credentials", "", "lan", "lan_on", "LAN_OFF",
        "lan-off", "refused ", "denied", "unreachable_host", "blocked"}) {
    int error = 0;
    reply.Set("error", name);
    EXPECT_FALSE(ValidateReply(reply, ReplySpec{"connect", 0}, &error)) << name;
  }
  reply.Set("error", 385);
  int error = 0;
  EXPECT_FALSE(ValidateReply(reply, ReplySpec{"connect", 0}, &error));
}

TEST(CmBrokerProtocolTest, LocalRoutesHaveNoCallerSuppliedAddressOrAccount) {
  for (
      const std::string_view text :
      {R"({"op":"local_check","destination":{"target":"guest","port":3000},"source":{"kind":"browser_navigation"}})",
       R"({"op":"local_check","destination":{"target":"host","port":3000},"source":{"kind":"local","initiator":{"target":"guest","port":5173},"top_frame":{"target":"guest","port":5173}}})",
       R"({"op":"local_check","destination":{"target":"host","port":3000},"source":{"kind":"background_worker","initiator":{"target":"guest","port":5173}}})",
       R"({"op":"local_connect","policy_revision":1,"connection":1,"target":"host","port":3000})"}) {
    auto request = base::JSONReader::ReadDict(text, base::JSON_PARSE_RFC, 16);
    ASSERT_TRUE(request);
    EXPECT_TRUE(InspectRequest(*request));
    request->Set("account", "other");
    EXPECT_FALSE(InspectRequest(*request));
    request->Remove("account");
    request->Set("ip", "127.0.0.1");
    EXPECT_FALSE(InspectRequest(*request));
  }
  for (
      const std::string_view text :
      {R"({"op":"local_check","destination":{"target":"guest","port":0},"source":{"kind":"browser_navigation"}})",
       R"({"op":"local_check","destination":{"target":"host","port":3000},"source":{"kind":"browser_navigation","initiator":{"target":"guest","port":5173}}})",
       R"({"op":"local_connect","policy_revision":1,"connection":1,"target":"host","port":65536})",
       R"({"op":"local_connect","policy_revision":1,"connection":1,"target":"other","port":3000})"}) {
    auto request = base::JSONReader::ReadDict(text, base::JSON_PARSE_RFC, 16);
    ASSERT_TRUE(request);
    EXPECT_FALSE(InspectRequest(*request));
  }
}

}  // namespace
}  // namespace network::cm
