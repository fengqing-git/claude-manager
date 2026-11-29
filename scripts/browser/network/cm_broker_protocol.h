// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef SERVICES_NETWORK_CM_BROKER_PROTOCOL_H_
#define SERVICES_NETWORK_CM_BROKER_PROTOCOL_H_

#include <cstddef>
#include <cstdint>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

#include "base/component_export.h"
#include "base/values.h"

namespace network::cm {

inline constexpr size_t kMaxFrame = 65536;
inline constexpr size_t kMaxData = 16384;
inline constexpr size_t kMaxPending = 256;
inline constexpr size_t kMaxConnections = 64;

struct ReplySpec {
  std::string operation;
  size_t data_limit = 0;
};

COMPONENT_EXPORT(NETWORK_SERVICE) std::optional<uint32_t> ReadUnsigned(
    const base::Value* value);
COMPONENT_EXPORT(NETWORK_SERVICE) void SetUnsigned(
    base::DictValue& value, std::string_view key, uint32_t number);
COMPONENT_EXPORT(NETWORK_SERVICE) std::optional<ReplySpec> InspectRequest(
    const base::DictValue& request);
COMPONENT_EXPORT(NETWORK_SERVICE) std::optional<std::string> EncodeFrame(
    const base::DictValue& message);
COMPONENT_EXPORT(NETWORK_SERVICE) bool ValidateReply(const base::DictValue& reply,
                   const ReplySpec& spec,
                   int* error);

class COMPONENT_EXPORT(NETWORK_SERVICE) FrameDecoder {
 public:
  bool Push(std::string_view bytes, std::vector<base::DictValue>* messages);

 private:
  std::string buffered_;
};

}  // namespace network::cm

#endif  // SERVICES_NETWORK_CM_BROKER_PROTOCOL_H_
