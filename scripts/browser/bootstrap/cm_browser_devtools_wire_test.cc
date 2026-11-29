// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "chrome/common/cm_browser_devtools_wire.h"

#include <map>
#include <string>

#include "base/base64.h"
#include "base/json/json_reader.h"
#include "base/json/json_writer.h"
#include "base/values.h"
#include "chrome/common/cm_browser_config.h"
#include "testing/gtest/include/gtest/gtest.h"
#include "url/gurl.h"

namespace cm_browser {
namespace {

constexpr char kGeneration[] = "0123456789abcdef0123456789abcdef";

TEST(CmBrowserDevToolsWire, CommittedPrivilegedTargetsAreNeverAttachable) {
  for (const auto* url :
       {"", "about:blank", "about:blank#fixture", "https://example.invalid/",
        "http://example.invalid/", "data:text/html,fixture",
        "blob:https://example.invalid/fixture",
        "blob:http://example.invalid/fixture", "blob:null/fixture"}) {
    EXPECT_TRUE(DevToolsMayAttachToURL(GURL(url), false)) << url;
    EXPECT_FALSE(DevToolsMayAttachToURL(GURL(url), true)) << url;
  }
  for (const auto* url :
       {"chrome://settings/", "chrome-untrusted://fixture/",
        "chrome-extension://fixture/page.html", "devtools://devtools/",
        "file:///fixture.html", "blob:chrome-extension://fixture/worker",
        "blob:chrome://settings/worker", "blob:file:///worker",
        "blob:blob:https://example.invalid/worker", "blob:http://[",
        "blob:null/", "blob:data:worker",
        "filesystem:https://example.invalid/temporary/file", "about:crash",
        "http://["}) {
    EXPECT_FALSE(DevToolsMayAttachToURL(GURL(url), false)) << url;
  }
}

std::string Input(std::string_view data, int index = 0, bool last = true) {
  auto value = base::DictValue()
                   .Set("v", 1)
                   .Set("op", "devtools")
                   .Set("generation", kGeneration)
                   .Set("index", index)
                   .Set("last", last)
                   .Set("data", base::Base64Encode(data));
  std::string result;
  base::JSONWriter::Write(value, &result);
  return result;
}

TEST(CmBrowserDevToolsWire, AcceptsOnlyExactVersionedFlatEnvelopes) {
  const std::string prefix = R"({"v":1,"op":"devtools_attach","generation":")";
  auto attach = ParseDevToolsCommand(prefix + kGeneration + "\"}");
  ASSERT_TRUE(attach);
  EXPECT_EQ(attach->operation, DevToolsOperation::kAttach);
  EXPECT_EQ(attach->generation, kGeneration);
  for (const auto& frame :
       {prefix + kGeneration + R"(","v":1})",
        prefix + kGeneration + R"(","\u0076":1})",
        prefix + kGeneration + R"(","extra":true})",
        prefix + std::string(32, 'A') + "\"}",
        std::string(R"({"v":true,"op":"devtools_attach","generation":")") +
            kGeneration + "\"}",
        prefix + kGeneration + R"(","extra":{"nested":1}})"}) {
    auto parsed = ParseDevToolsCommand(frame);
    ASSERT_TRUE(parsed);
    EXPECT_EQ(parsed->operation, DevToolsOperation::kInvalid) << frame;
  }
  EXPECT_FALSE(ParseDevToolsCommand(R"({"v":1,"op":"close"})"));
  EXPECT_FALSE(ParseDevToolsCommand(
      R"({"v":1,"op":"open","url":"https://example.invalid/"})"));
  EXPECT_FALSE(ParseDevToolsCommand(std::string(65537, 'x')));
  auto ambiguous = ParseDevToolsCommand(
      prefix + kGeneration +
      R"(","generation":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"})");
  ASSERT_TRUE(ambiguous);
  EXPECT_EQ(ambiguous->operation, DevToolsOperation::kInvalid);
  EXPECT_TRUE(ambiguous->generation.empty());
}

TEST(CmBrowserDevToolsWire, RequiresCanonicalBase64AndIntegerSequence) {
  const auto valid = Input("protocol bytes");
  auto parsed = ParseDevToolsCommand(valid);
  ASSERT_TRUE(parsed);
  EXPECT_EQ(parsed->operation, DevToolsOperation::kData);
  EXPECT_EQ(parsed->data, "protocol bytes");
  for (auto value : {Input("x", -1), Input("", 0, false),
                     Input(std::string(kDevToolsChunkBytes + 1, 'x'))}) {
    auto invalid = ParseDevToolsCommand(value);
    ASSERT_TRUE(invalid);
    EXPECT_EQ(invalid->operation, DevToolsOperation::kInvalid);
  }
  for (const auto* data : {"AB==", "YQ", "YQ==\n", "YQ-_"}) {
    auto object = base::JSONReader::ReadDict(Input("a"), base::JSON_PARSE_RFC);
    ASSERT_TRUE(object);
    object->Set("data", data);
    std::string frame;
    base::JSONWriter::Write(*object, &frame);
    auto invalid = ParseDevToolsCommand(frame);
    ASSERT_TRUE(invalid);
    EXPECT_EQ(invalid->operation, DevToolsOperation::kInvalid);
  }
  auto object = base::JSONReader::ReadDict(valid, base::JSON_PARSE_RFC);
  ASSERT_TRUE(object);
  object->Set("index", 0.5);
  std::string frame;
  base::JSONWriter::Write(*object, &frame);
  EXPECT_EQ(ParseDevToolsCommand(frame)->operation,
            DevToolsOperation::kInvalid);
}

TEST(CmBrowserDevToolsWire, FragmentsAreBoundedAndPreserveExactBytes) {
  const std::string message =
      std::string(kDevToolsChunkBytes - 1, 'x') + "\xE5\x8F\xB0\xE7\x81\xA3";
  DevToolsAssembler assembler;
  int index = 0;
  for (size_t offset = 0; offset < message.size();
       offset += kDevToolsChunkBytes, ++index) {
    auto command = ParseDevToolsCommand(
        Input(std::string_view(message).substr(offset, kDevToolsChunkBytes),
              index, offset + kDevToolsChunkBytes >= message.size()));
    ASSERT_TRUE(command);
    auto result =
        assembler.Push(*command, kDevToolsInputBudget - assembler.buffered());
    EXPECT_EQ(result, command->last ? DevToolsAssembler::Result::kComplete
                                    : DevToolsAssembler::Result::kIncomplete);
    auto output =
        DevToolsDataFrame(kGeneration, index, command->last, command->data);
    EXPECT_LE(output.size(), 65536u);
    auto decoded = base::JSONReader::ReadDict(output, base::JSON_PARSE_RFC);
    ASSERT_TRUE(decoded);
    EXPECT_EQ(*decoded->FindString("event"), "devtools");
    EXPECT_EQ(decoded->FindInt("index"), index);
    EXPECT_EQ(*decoded->FindString("generation"), kGeneration);
  }
  EXPECT_EQ(assembler.TakeMessage(), message);
  EXPECT_EQ(assembler.buffered(), 0u);
  EXPECT_EQ(
      assembler.Push(*ParseDevToolsCommand(Input("new")), kDevToolsInputBudget),
      DevToolsAssembler::Result::kComplete);
  EXPECT_EQ(assembler.TakeMessage(), "new");
}

TEST(CmBrowserDevToolsWire, SequenceAndBothMemoryLimitsAreEnforced) {
  DevToolsAssembler assembler;
  auto command = *ParseDevToolsCommand(
      Input(std::string(kDevToolsChunkBytes, 'x'), 0, false));
  for (size_t offset = 0; offset < kDevToolsInputBytes;
       offset += kDevToolsChunkBytes) {
    command.index = static_cast<int>(offset / kDevToolsChunkBytes);
    EXPECT_EQ(assembler.Push(command, kDevToolsInputBudget - offset),
              DevToolsAssembler::Result::kIncomplete);
  }
  ++command.index;
  EXPECT_EQ(assembler.Push(command, kDevToolsInputBudget),
            DevToolsAssembler::Result::kLimit);
  EXPECT_EQ(assembler.buffered(), kDevToolsInputBytes);
  command.data.clear();
  command.last = true;
  EXPECT_EQ(assembler.Push(command, kDevToolsInputBudget),
            DevToolsAssembler::Result::kComplete);
  assembler.TakeMessage();
  command = *ParseDevToolsCommand(Input("bounded"));
  EXPECT_EQ(assembler.Push(command, 6), DevToolsAssembler::Result::kLimit);
  EXPECT_EQ(assembler.buffered(), 0u);
  ++command.index;
  EXPECT_EQ(assembler.Push(command, kDevToolsInputBudget),
            DevToolsAssembler::Result::kInvalid);
}

TEST(CmBrowserDevToolsWire, OutputQueueTakesAFullReplayOnEveryConnection) {
  // V8 keeps 1000 console messages and Blink 1000 log entries per page.
  EXPECT_GE(kDevToolsOutputPackets, 2u * 1000u * kDevToolsConnections);
  EXPECT_LE(kDevToolsOutputPackets * 1024u, kDevToolsOutputBudget);
}

TEST(CmBrowserDevToolsWire, InterleavedAssemblersDoNotShareMessagesOrSequence) {
  std::map<std::string, DevToolsAssembler> channels;
  auto a = *ParseDevToolsCommand(Input("first", 0, false));
  auto b = *ParseDevToolsCommand(Input("other"));
  b.generation = std::string(32, 'b');
  EXPECT_EQ(channels[a.generation].Push(a, kDevToolsInputBudget),
            DevToolsAssembler::Result::kIncomplete);
  EXPECT_EQ(channels[b.generation].Push(b, kDevToolsInputBudget - 5),
            DevToolsAssembler::Result::kComplete);
  EXPECT_EQ(channels[b.generation].TakeMessage(), "other");
  a.index = 1;
  a.last = true;
  a.data = " last";
  EXPECT_EQ(channels[a.generation].Push(a, kDevToolsInputBudget - 5),
            DevToolsAssembler::Result::kComplete);
  EXPECT_EQ(channels[a.generation].TakeMessage(), "first last");
}

TEST(CmBrowserDevToolsWire,
     PrivilegeDelegationAndBrowserTerminationReturnErrors) {
  for (const auto* method :
       {"Target.exposeDevToolsProtocol", "Target.sendMessageToTarget",
        "Target.createBrowserContext", "Target.disposeBrowserContext",
        "Browser.close", "Browser.crash", "Browser.crashGpuProcess"}) {
    auto command = base::DictValue()
                       .Set("id", 17)
                       .Set("method", method)
                       .Set("sessionId", "flat-session");
    std::string message;
    base::JSONWriter::Write(command, &message);
    auto error = DevToolsRequestError(message);
    ASSERT_TRUE(error);
    auto object = base::JSONReader::ReadDict(*error, base::JSON_PARSE_RFC);
    ASSERT_TRUE(object);
    EXPECT_EQ(object->FindInt("id"), 17);
    EXPECT_EQ(*object->FindString("sessionId"), "flat-session");
    ASSERT_TRUE(object->FindDict("error"));
    EXPECT_EQ(object->FindDict("error")->FindInt("code"), -32000);
  }
  EXPECT_FALSE(
      DevToolsRequestError(R"({"id":1,"method":"Browser.getVersion"})"));
  EXPECT_FALSE(DevToolsRequestError(
      R"JSON({"id":2,"method":"Runtime.evaluate","sessionId":"flat-session","params":{"expression":"({method:'Browser.close'})"}})JSON"));
  EXPECT_FALSE(DevToolsRequestError(
      R"({"id":3,"method":"Target.attachToTarget","params":{"targetId":"page","flatten":true}})"));
  EXPECT_FALSE(DevToolsRequestError(
      R"({"id":4,"method":"Page.captureScreenshot","sessionId":"flat-session","params":{}})"));
}

TEST(CmBrowserDevToolsWire, DuplicateMethodCannotBypassTheRequestGuard) {
  for (
      const auto* request :
      {R"({"id":1,"method":"Browser.close","method":"Browser.getVersion"})",
       R"({"id":1,"method":"Browser.getVersion","m\u0065thod":"Browser.close"})",
       R"({"id":1,"method":"Runtime.evaluate","params":[]})",
       R"({"id":1,"method":"Browser.getVersion","sessionId":4})"}) {
    auto error = DevToolsRequestError(request);
    ASSERT_TRUE(error);
    auto object = base::JSONReader::ReadDict(*error, base::JSON_PARSE_RFC);
    ASSERT_TRUE(object);
    EXPECT_EQ(object->FindDict("error")->FindInt("code"), -32600);
  }
}

TEST(CmBrowserDevToolsWire, OnlyTrustedConfigurationAcceptsExactAboutBlank) {
  auto object = base::DictValue()
                    .Set("v", 1)
                    .Set("op", "configure")
                    .Set("account", kGeneration)
                    .Set("name", "MCP unit fixture")
                    .Set("color", "#AABBCC")
                    .Set("algorithm", 1)
                    .Set("seed", std::string(64, '1'))
                    .Set("url", "about:blank")
                    .Set("language", "en-US")
                    .Set("timezone", "UTC")
                    .Set("geo_latitude", base::Value())
                    .Set("geo_longitude", base::Value())
                    .Set("geo_accuracy", base::Value());
  std::string frame;
  base::JSONWriter::Write(object, &frame);
  auto configuration = ParseConfiguration(frame);
  ASSERT_TRUE(configuration);
  EXPECT_TRUE(configuration->url.is_empty());
  EXPECT_EQ(configuration->raw_url, "about:blank");
  EXPECT_TRUE(CompleteConfiguration(*configuration));
  EXPECT_EQ(configuration->url.spec(), "about:blank");
  EXPECT_FALSE(
      ParseControlCommand(R"({"v":1,"op":"open","url":"about:blank"})"));
  for (const auto* url :
       {"about:blank#x", "about:blank?x", "about:srcdoc", "ABOUT:blank",
        " about:blank", "about:blank/", "file:///private/test",
        "data:text/html,test", "javascript:void(0)"}) {
    object.Set("url", url);
    base::JSONWriter::Write(object, &frame);
    EXPECT_FALSE(ParseConfiguration(frame)) << url;
  }
}

}  // namespace
}  // namespace cm_browser
