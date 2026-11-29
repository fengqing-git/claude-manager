// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "services/network/cm_broker_test_support.h"

namespace network::cm {

FakeBrokerChannel::FakeBrokerChannel() = default;
FakeBrokerChannel::~FakeBrokerChannel() = default;

bool FakeBrokerChannel::Start(DataCallback data, ErrorCallback error) {
  data_ = std::move(data);
  error_ = std::move(error);
  return may_start;
}

bool FakeBrokerChannel::Send(std::string frame) {
  if (closed || !may_send) {
    return false;
  }
  frames.push_back(std::move(frame));
  return true;
}

void FakeBrokerChannel::Close() {
  closed = true;
}

}  // namespace network::cm
