// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "chrome/common/cm_browser_local_service_wire.h"

#include "base/json/json_reader.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace cm_browser {
namespace {

constexpr char kValid[] =
    R"({"v":1,"op":"local_policy","id":7,"local_revision":9,"local_guest_ports":[3000,5173],"local_host_ports":[3000]})";

TEST(CmLocalServiceWireTest, AcceptsOnlyExplicitPortsAndNamespace) {
  auto command = ParseLocalServiceCommand(kValid);
  ASSERT_TRUE(command);
  EXPECT_EQ(command->id, 7u);
  EXPECT_EQ(command->snapshot.revision, 9u);
  EXPECT_EQ(command->snapshot.guest_ports, (std::vector<uint16_t>{3000, 5173}));
  EXPECT_EQ(command->snapshot.host_ports, (std::vector<uint16_t>{3000}));
  ASSERT_TRUE(ParseLocalServiceCommand(
      R"({"v":1,"op":"local_policy","id":2147483647,"local_revision":2147483647,"local_guest_ports":[],"local_host_ports":[]})"));
}

TEST(CmLocalServiceWireTest, RejectsAmbiguousFieldsAndPortRanges) {
  for (
      const std::string_view invalid :
      {R"({"v":1,"op":"local_policy","id":7,"id":8,"local_revision":9,"local_guest_ports":[],"local_host_ports":[]})",
       R"({"v":1,"op":"local_policy","\u0069d":7,"local_revision":9,"local_guest_ports":[],"local_host_ports":[]})",
       R"({"v":1,"op":"local_policy","id":7,"local_revision":9,"local_guest_ports":[],"local_host_ports":[],"account":"other"})",
       R"({"v":1,"op":"local_policy","id":0,"local_revision":9,"local_guest_ports":[],"local_host_ports":[]})",
       R"({"v":1,"op":"local_policy","id":7,"local_revision":0,"local_guest_ports":[],"local_host_ports":[]})",
       R"({"v":1,"op":"local_policy","id":7,"local_revision":9,"local_guest_ports":[0],"local_host_ports":[]})",
       R"({"v":1,"op":"local_policy","id":7,"local_revision":9,"local_guest_ports":[3000,3000],"local_host_ports":[]})",
       R"({"v":1,"op":"local_policy","id":7,"local_revision":9,"local_guest_ports":[65536],"local_host_ports":[]})",
       R"({"v":1,"op":"local_policy","id":7,"local_revision":9,"local_guest_ports":[3000.0],"local_host_ports":[]})",
       R"({"v":1,"op":"local_policy","id":7,"local_revision":9,"local_guest_ports":["3000"],"local_host_ports":[]})",
       R"({"v":1,"op":"local_policy","id":2147483648,"local_revision":9,"local_guest_ports":[],"local_host_ports":[]})",
       R"({"v":1,"op":"local_policy","id":7,"local_revision":2147483648,"local_guest_ports":[],"local_host_ports":[]})",
       R"({"v":1,"op":"local_policy","id":7,"local_revision":9,"local_guest_ports":[],"local_host_ports":[]} trailing)"}) {
    EXPECT_FALSE(ParseLocalServiceCommand(invalid)) << invalid;
  }
}

TEST(CmLocalServiceWireTest, BoundsTheCombinedPortList) {
  base::DictValue object;
  object.Set("local_revision", 1);
  base::ListValue guest;
  for (int port = 1; port <= 64; ++port) {
    guest.Append(port);
  }
  object.Set("local_guest_ports", std::move(guest));
  object.Set("local_host_ports", base::ListValue());
  EXPECT_TRUE(ReadLocalServiceSnapshot(object));
  object.FindList("local_host_ports")->Append(65);
  EXPECT_FALSE(ReadLocalServiceSnapshot(object));
}

TEST(CmLocalServiceWireTest, AckNamesTheExactRequestAndGeneration) {
  auto reply = base::JSONReader::ReadDict(LocalServiceReply(7, 9, true),
                                          base::JSON_PARSE_RFC);
  ASSERT_TRUE(reply);
  EXPECT_EQ(reply->size(), 5u);
  EXPECT_EQ(reply->FindInt("v"), 1);
  EXPECT_EQ(*reply->FindString("event"), "local_policy");
  EXPECT_EQ(reply->FindInt("id"), 7);
  EXPECT_EQ(reply->FindInt("revision"), 9);
  EXPECT_EQ(reply->FindBool("ok"), true);
}

}  // namespace
}  // namespace cm_browser
