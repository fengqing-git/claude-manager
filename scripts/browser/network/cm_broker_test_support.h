// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef SERVICES_NETWORK_CM_BROKER_TEST_SUPPORT_H_
#define SERVICES_NETWORK_CM_BROKER_TEST_SUPPORT_H_

#include <algorithm>
#include <memory>
#include <utility>
#include <vector>

#include "base/check.h"
#include "base/check_op.h"
#include "services/network/cm_broker_channel.h"
#include "services/network/cm_broker_protocol.h"

namespace network::cm {

class FakeBrokerChannel final : public BrokerChannel {
 public:
  FakeBrokerChannel();
  ~FakeBrokerChannel() override;
  bool Start(DataCallback data, ErrorCallback error) override;
  bool Send(std::string frame) override;
  void Close() override;

  base::DictValue RequestAt(size_t index) {
    FrameDecoder decoder;
    std::vector<base::DictValue> messages;
    const std::string& frame = frames.at(index);
    for (size_t offset = 0; offset < frame.size(); offset += kMaxData) {
      CHECK(decoder.Push(std::string_view(frame).substr(offset, kMaxData),
                         &messages));
    }
    CHECK_EQ(messages.size(), 1u);
    return std::move(messages.front());
  }

  base::DictValue ReplyAt(size_t index) {
    const auto request = RequestAt(index);
    base::DictValue reply;
    reply.Set("v", 1);
    SetUnsigned(reply, "id", *ReadUnsigned(request.Find("id")));
    reply.Set("ok", true);
    return reply;
  }

  void Deliver(base::DictValue reply, size_t fragment = kMaxData) {
    const auto frame = EncodeFrame(reply);
    CHECK(frame);
    CHECK_GT(fragment, 0u);
    fragment = std::min(fragment, kMaxData);
    for (size_t offset = 0; offset < frame->size(); offset += fragment) {
      data_.Run(frame->substr(offset, fragment));
    }
  }

  void DeliverBytes(std::string bytes) { data_.Run(std::move(bytes)); }
  void End() { error_.Run(); }

  bool may_start = true;
  bool may_send = true;
  bool closed = false;
  std::vector<std::string> frames;

 private:
  DataCallback data_;
  ErrorCallback error_;
};

inline base::DictValue ResolveRequest() {
  return base::DictValue().Set("op", "resolve").Set("host", "example.com");
}

inline base::DictValue AddressReply(FakeBrokerChannel* channel, size_t index) {
  auto reply = channel->ReplyAt(index);
  base::ListValue addresses;
  addresses.Append("93.184.215.14");
  reply.Set("addresses", std::move(addresses));
  return reply;
}

}  // namespace network::cm

#endif  // SERVICES_NETWORK_CM_BROKER_TEST_SUPPORT_H_
