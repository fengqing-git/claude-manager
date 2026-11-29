// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "services/network/cm_broker_protocol.h"

#include <cmath>
#include <initializer_list>
#include <limits>
#include <set>
#include <utility>

#include "base/base64.h"
#include "base/json/json_reader.h"
#include "base/json/json_writer.h"
#include "net/base/ip_address.h"
#include "net/base/net_errors.h"

namespace network::cm {
namespace {

bool HasOnly(const base::DictValue& value,
             std::initializer_list<std::string_view> keys) {
  const std::set<std::string_view> allowed(keys);
  for (const auto item : value) {
    if (!allowed.contains(item.first)) {
      return false;
    }
  }
  return true;
}

bool HasUnambiguousKeys(std::string_view json) {
  // Wire replies need neither escaped strings nor nested objects.
  if (json.find('\\') != std::string_view::npos) {
    return false;
  }
  std::set<std::string_view> keys;
  bool has_object = false;
  for (size_t index = 0; index < json.size(); ++index) {
    if (json[index] == '{') {
      if (has_object) {
        return false;
      }
      has_object = true;
    } else if (json[index] == '"') {
      const size_t end = json.find('"', index + 1);
      if (end == std::string_view::npos) {
        return false;
      }
      const size_t next = json.find_first_not_of(" \t\r\n", end + 1);
      if (next != std::string_view::npos && json[next] == ':' &&
          !keys.insert(json.substr(index + 1, end - index - 1)).second) {
        return false;
      }
      index = end;
    }
  }
  return true;
}

bool IsIpv4(const base::Value& value) {
  if (!value.is_string()) {
    return false;
  }
  net::IPAddress address;
  return address.AssignFromIPLiteral(value.GetString()) && address.IsIPv4();
}

bool DecodeData(const base::DictValue& value, size_t limit, size_t* length) {
  const auto* encoded = value.FindString("data");
  if (!encoded || encoded->size() > 4 * ((limit + 2) / 3)) {
    return false;
  }
  std::string decoded;
  if (!base::Base64Decode(*encoded, &decoded) || decoded.size() > limit) {
    return false;
  }
  *length = decoded.size();
  return true;
}

bool IsLocalEndpoint(const base::DictValue* endpoint) {
  if (!endpoint || !HasOnly(*endpoint, {"target", "port"})) {
    return false;
  }
  const auto* target = endpoint->FindString("target");
  const auto port = ReadUnsigned(endpoint->Find("port"));
  return target && (*target == "guest" || *target == "host") && port &&
         *port <= 65535;
}

bool IsLocalSource(const base::DictValue* source) {
  if (!source) {
    return false;
  }
  const auto* kind = source->FindString("kind");
  if (!kind) {
    return false;
  }
  if (*kind == "browser_navigation") {
    return HasOnly(*source, {"kind"});
  }
  if (*kind == "background_worker") {
    return HasOnly(*source, {"kind", "initiator"}) &&
           IsLocalEndpoint(source->FindDict("initiator"));
  }
  return *kind == "local" &&
         HasOnly(*source, {"kind", "initiator", "top_frame"}) &&
         IsLocalEndpoint(source->FindDict("initiator")) &&
         IsLocalEndpoint(source->FindDict("top_frame"));
}

}  // namespace

std::optional<uint32_t> ReadUnsigned(const base::Value* value) {
  if (!value || (!value->is_int() && !value->is_double())) {
    return std::nullopt;
  }
  const double number = value->GetDouble();
  if (!std::isfinite(number) || number < 1 ||
      number > std::numeric_limits<uint32_t>::max() ||
      std::floor(number) != number) {
    return std::nullopt;
  }
  return static_cast<uint32_t>(number);
}

void SetUnsigned(base::DictValue& value,
                 std::string_view key,
                 uint32_t number) {
  value.Set(key, static_cast<double>(number));
}

std::optional<ReplySpec> InspectRequest(const base::DictValue& request) {
  const auto* operation = request.FindString("op");
  if (!operation) {
    return std::nullopt;
  }
  if (*operation == "resolve") {
    const auto* host = request.FindString("host");
    if (HasOnly(request, {"op", "host"}) && host && !host->empty() &&
        host->size() <= 253 && host->find('\0') == std::string::npos) {
      return ReplySpec{*operation, 0};
    }
    return std::nullopt;
  }
  if (*operation == "local_check") {
    if (HasOnly(request, {"op", "destination", "source"}) &&
        IsLocalEndpoint(request.FindDict("destination")) &&
        IsLocalSource(request.FindDict("source"))) {
      return ReplySpec{*operation, 0};
    }
    return std::nullopt;
  }
  if (!ReadUnsigned(request.Find("connection"))) {
    return std::nullopt;
  }
  if (*operation == "local_connect") {
    const auto* target = request.FindString("target");
    const auto port = ReadUnsigned(request.Find("port"));
    const auto revision = ReadUnsigned(request.Find("policy_revision"));
    if (HasOnly(request,
                {"op", "connection", "target", "port", "policy_revision"}) &&
        target && (*target == "guest" || *target == "host") && port &&
        *port <= 65535 && revision && *revision <= 2147483647u) {
      return ReplySpec{*operation, 0};
    }
  } else if (*operation == "connect") {
    const auto* address = request.Find("ip");
    const auto port = ReadUnsigned(request.Find("port"));
    if (HasOnly(request, {"op", "connection", "ip", "port"}) && address &&
        IsIpv4(*address) && port && *port <= 65535) {
      return ReplySpec{*operation, 0};
    }
  } else if (*operation == "read") {
    const auto limit = ReadUnsigned(request.Find("limit"));
    if (HasOnly(request, {"op", "connection", "limit"}) && limit &&
        *limit <= kMaxData) {
      return ReplySpec{*operation, *limit};
    }
  } else if (*operation == "write") {
    size_t length = 0;
    if (HasOnly(request, {"op", "connection", "data"}) &&
        DecodeData(request, kMaxData, &length) && length > 0) {
      return ReplySpec{*operation, length};
    }
  } else if (*operation == "close" && HasOnly(request, {"op", "connection"})) {
    return ReplySpec{*operation, 0};
  }
  return std::nullopt;
}

std::optional<std::string> EncodeFrame(const base::DictValue& message) {
  auto json = base::WriteJsonWithOptions(
      message, base::OPTIONS_OMIT_DOUBLE_TYPE_PRESERVATION, 16);
  if (!json || json->empty() || json->size() > kMaxFrame) {
    return std::nullopt;
  }
  const uint32_t length = static_cast<uint32_t>(json->size());
  std::string frame(4, '\0');
  for (size_t index = 0; index < 4; ++index) {
    frame[index] = static_cast<char>((length >> (24 - index * 8)) & 0xff);
  }
  frame.append(*json);
  return frame;
}

bool ValidateReply(const base::DictValue& reply,
                   const ReplySpec& spec,
                   int* error) {
  if (reply.FindInt("v") != 1 || !ReadUnsigned(reply.Find("id"))) {
    return false;
  }
  const auto success = reply.FindBool("ok");
  if (!success) {
    return false;
  }
  if (!*success) {
    if (!HasOnly(reply, {"v", "id", "ok", "error"})) {
      return false;
    }
    const auto* name = reply.FindString("error");
    if (!name) {
      return false;
    }
    if (*name == "unavailable") {
      *error = net::ERR_PROXY_CONNECTION_FAILED;
    } else if (*name == "rejected") {
      *error = net::ERR_NETWORK_ACCESS_DENIED;
    } else if (*name == "lan_off") {
      *error = net::ERR_BLOCKED_BY_LOCAL_NETWORK_ACCESS_CHECKS;
    } else if (*name == "refused") {
      *error = net::ERR_CONNECTION_REFUSED;
    } else if (*name == "unreachable") {
      *error = net::ERR_ADDRESS_UNREACHABLE;
    } else if (*name == "timeout") {
      *error = net::ERR_TIMED_OUT;
    } else if (*name == "closed") {
      *error = net::ERR_CONNECTION_CLOSED;
    } else if (*name == "invalid") {
      *error = net::ERR_INVALID_ARGUMENT;
    } else {
      return false;
    }
    return true;
  }
  *error = net::OK;
  if (spec.operation == "resolve") {
    const auto* addresses = reply.FindList("addresses");
    if (!HasOnly(reply, {"v", "id", "ok", "addresses"}) || !addresses) {
      return false;
    }
    for (const auto& address : *addresses) {
      if (!IsIpv4(address)) {
        return false;
      }
    }
    return true;
  }
  if (spec.operation == "read") {
    size_t length = 0;
    return HasOnly(reply, {"v", "id", "ok", "data"}) &&
           DecodeData(reply, spec.data_limit, &length);
  }
  if (spec.operation == "write") {
    const auto count = ReadUnsigned(reply.Find("count"));
    return HasOnly(reply, {"v", "id", "ok", "count"}) && count &&
           *count <= spec.data_limit;
  }
  return HasOnly(reply, {"v", "id", "ok"});
}

bool FrameDecoder::Push(std::string_view bytes,
                        std::vector<base::DictValue>* messages) {
  if (bytes.size() > kMaxData || buffered_.size() > kMaxFrame + 4) {
    return false;
  }
  buffered_.append(bytes);
  while (buffered_.size() >= 4) {
    uint32_t length = 0;
    for (size_t index = 0; index < 4; ++index) {
      length = (length << 8) | static_cast<uint8_t>(buffered_[index]);
    }
    if (length == 0 || length > kMaxFrame) {
      return false;
    }
    if (buffered_.size() < length + 4) {
      return true;
    }
    const auto json = std::string_view(buffered_).substr(4, length);
    if (!HasUnambiguousKeys(json)) {
      return false;
    }
    auto message = base::JSONReader::ReadDict(json, base::JSON_PARSE_RFC, 16);
    if (!message) {
      return false;
    }
    messages->push_back(std::move(*message));
    buffered_.erase(0, length + 4);
  }
  return true;
}

}  // namespace network::cm
