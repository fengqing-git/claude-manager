// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "chrome/common/cm_browser_local_service_wire.h"

#include <set>
#include <utility>

#include "base/json/json_reader.h"
#include "base/json/json_writer.h"

namespace cm_browser {
namespace {

bool ReadPorts(const base::ListValue* list, std::vector<uint16_t>& result) {
  if (!list || list->size() > 64) {
    return false;
  }
  std::set<int> seen;
  for (const auto& value : *list) {
    const auto port = value.GetIfInt();
    if (!port || *port <= 0 || *port > 65535 || !seen.insert(*port).second) {
      return false;
    }
    result.push_back(static_cast<uint16_t>(*port));
  }
  return true;
}

bool FlatMembers(std::string_view frame, size_t expected) {
  size_t members = 0;
  bool quoted = false;
  for (char c : frame) {
    if (quoted) {
      if (c == '\\') {
        return false;
      } else if (c == '"') {
        quoted = false;
      }
    } else if (c == '"') {
      quoted = true;
    } else if (c == ':') {
      ++members;
    }
  }
  return members == expected;
}

}  // namespace

std::optional<net::cm_local_services::Snapshot> ReadLocalServiceSnapshot(
    const base::DictValue& object) {
  const auto revision = object.FindInt("local_revision");
  net::cm_local_services::Snapshot result;
  if (!revision || *revision <= 0 ||
      !ReadPorts(object.FindList("local_guest_ports"), result.guest_ports) ||
      !ReadPorts(object.FindList("local_host_ports"), result.host_ports) ||
      result.guest_ports.size() + result.host_ports.size() > 64) {
    return std::nullopt;
  }
  result.revision = static_cast<uint32_t>(*revision);
  return result;
}

std::optional<LocalServiceCommand> ParseLocalServiceCommand(
    std::string_view frame) {
  if (frame.empty() || frame.size() > 4096) {
    return std::nullopt;
  }
  auto object = base::JSONReader::ReadDict(frame, base::JSON_PARSE_RFC, 4);
  if (!object || object->size() != 6 || !FlatMembers(frame, 6) ||
      object->FindInt("v") != 1 || !object->FindString("op") ||
      *object->FindString("op") != "local_policy") {
    return std::nullopt;
  }
  const auto id = object->FindInt("id");
  auto snapshot = ReadLocalServiceSnapshot(*object);
  if (!id || *id <= 0 || !snapshot) {
    return std::nullopt;
  }
  return LocalServiceCommand{static_cast<uint32_t>(*id), std::move(*snapshot)};
}

std::string LocalServiceReply(uint32_t id, uint32_t revision, bool applied) {
  auto value = base::DictValue()
                   .Set("v", 1)
                   .Set("event", "local_policy")
                   .Set("id", static_cast<int>(id))
                   .Set("revision", static_cast<int>(revision))
                   .Set("ok", applied);
  std::string frame;
  base::JSONWriter::Write(value, &frame);
  return frame;
}

}  // namespace cm_browser
