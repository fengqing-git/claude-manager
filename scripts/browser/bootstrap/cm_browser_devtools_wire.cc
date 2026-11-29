// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "chrome/common/cm_browser_devtools_wire.h"

#include <algorithm>
#include <utility>

#include "base/base64.h"
#include "base/json/json_reader.h"
#include "base/json/json_writer.h"
#include "base/values.h"
#include "url/gurl.h"

namespace cm_browser {
namespace {

bool Generation(std::string_view value) {
  return value.size() == 32 && std::ranges::all_of(value, [](char c) {
           return (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f');
         });
}

bool FlatMembers(std::string_view frame, size_t expected) {
  size_t members = 0;
  bool quoted = false;
  bool escaped = false;
  for (char c : frame) {
    if (quoted) {
      if (escaped) {
        escaped = false;
      } else if (c == '\\') {
        escaped = true;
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

bool TopLevelMembers(std::string_view message, size_t expected) {
  size_t members = 0;
  int depth = 0;
  bool quoted = false;
  bool escaped = false;
  for (char c : message) {
    if (quoted) {
      if (escaped) {
        escaped = false;
      } else if (c == '\\') {
        escaped = true;
      } else if (c == '"') {
        quoted = false;
      }
    } else if (c == '"') {
      quoted = true;
    } else if (c == '{' || c == '[') {
      ++depth;
    } else if (c == '}' || c == ']') {
      --depth;
    } else if (c == ':' && depth == 1) {
      ++members;
    }
  }
  return members == expected;
}

std::string Encode(base::DictValue value) {
  std::string result;
  base::JSONWriter::Write(value, &result);
  return result;
}

}  // namespace

bool DevToolsMayAttachToURL(const GURL& url, bool is_webui) {
  if (is_webui || (!url.is_empty() && !url.is_valid())) {
    return false;
  }
  if (url.SchemeIs("blob")) {
    const auto content = url.GetContentPiece();
    const GURL inner(content);
    return (content.starts_with("null/") && content.size() > 5) ||
           (inner.is_valid() && inner.SchemeIsHTTPOrHTTPS());
  }
  return url.is_empty() || url.SchemeIsHTTPOrHTTPS() || url.IsAboutBlank() ||
         url.SchemeIs("data");
}

std::optional<DevToolsCommand> ParseDevToolsCommand(std::string_view frame) {
  if (frame.empty() || frame.size() > 65536) {
    return std::nullopt;
  }
  auto object = base::JSONReader::ReadDict(frame, base::JSON_PARSE_RFC, 4);
  const auto* op = object ? object->FindString("op") : nullptr;
  if (!op || !op->starts_with("devtools")) {
    return std::nullopt;
  }
  DevToolsCommand result;
  if (!FlatMembers(frame, object->size())) {
    return result;
  }
  const auto* generation = object->FindString("generation");
  if (generation && Generation(*generation)) {
    result.generation = *generation;
  }
  if (result.generation.empty() || object->FindInt("v") != 1) {
    return result;
  }
  if (object->size() == 3 && *op == "devtools_attach") {
    result.operation = DevToolsOperation::kAttach;
  } else if (object->size() == 3 && *op == "devtools_detach") {
    result.operation = DevToolsOperation::kDetach;
  } else if (object->size() == 6 && *op == "devtools") {
    const auto index = object->FindInt("index");
    const auto last = object->FindBool("last");
    const auto* data = object->FindString("data");
    if (!index || *index < 0 || !last || !data || data->size() > 43692 ||
        !base::Base64Decode(*data, &result.data) ||
        result.data.size() > kDevToolsChunkBytes ||
        base::Base64Encode(result.data) != *data ||
        (!*last && result.data.empty())) {
      return result;
    }
    result.operation = DevToolsOperation::kData;
    result.index = *index;
    result.last = *last;
  }
  return result;
}

std::string DevToolsDataFrame(std::string_view generation,
                              int index,
                              bool last,
                              std::string_view data) {
  return Encode(base::DictValue()
                    .Set("v", 1)
                    .Set("event", "devtools")
                    .Set("generation", generation)
                    .Set("index", index)
                    .Set("last", last)
                    .Set("data", base::Base64Encode(data)));
}

std::string DevToolsNotice(std::string_view generation,
                           std::string_view event,
                           std::string_view reason) {
  auto value = base::DictValue()
                   .Set("v", 1)
                   .Set("event", event)
                   .Set("generation", generation);
  if (!reason.empty()) {
    value.Set("reason", reason);
  }
  return Encode(std::move(value));
}

std::optional<std::string> DevToolsRequestError(std::string_view message) {
  auto request = base::JSONReader::ReadDict(message, base::JSON_PARSE_RFC, 100);
  auto id = request ? request->FindInt("id") : std::nullopt;
  const auto* method = request ? request->FindString("method") : nullptr;
  const auto* session = request ? request->FindString("sessionId") : nullptr;
  bool valid = request && id && *id >= 0 && method && !method->empty() &&
               method->size() <= 256 &&
               TopLevelMembers(message, request->size()) &&
               (!request->contains("params") || request->FindDict("params")) &&
               (!request->contains("sessionId") ||
                (session && !session->empty() && session->size() <= 256));
  if (valid) {
    for (const auto [key, value] : *request) {
      if (key != "id" && key != "method" && key != "params" &&
          key != "sessionId") {
        valid = false;
      }
    }
  }
  constexpr std::string_view denied[] = {"Target.exposeDevToolsProtocol",
                                         "Target.sendMessageToTarget",
                                         "Target.createBrowserContext",
                                         "Target.disposeBrowserContext",
                                         "Browser.close",
                                         "Browser.crash",
                                         "Browser.crashGpuProcess"};
  if (valid && std::ranges::find(denied, *method) == std::end(denied)) {
    return std::nullopt;
  }
  auto response = base::DictValue().Set(
      "error",
      base::DictValue()
          .Set("code", valid ? -32000 : -32600)
          .Set("message",
               valid ? "Command is disabled for this managed connection"
                     : "Invalid CDP request"));
  if (id) {
    response.Set("id", *id);
  } else {
    response.Set("id", base::Value());
  }
  if (session && !session->empty() && session->size() <= 256) {
    response.Set("sessionId", *session);
  }
  return Encode(std::move(response));
}

DevToolsAssembler::Result DevToolsAssembler::Push(
    const DevToolsCommand& command,
    size_t remaining_budget) {
  if (command.operation != DevToolsOperation::kData ||
      command.index != next_index_ ||
      command.data.size() > kDevToolsChunkBytes ||
      (command.last && command.data.empty() && data_.empty()) ||
      (!command.last && command.data.empty())) {
    return Result::kInvalid;
  }
  if (command.data.size() > remaining_budget ||
      command.data.size() > kDevToolsInputBytes - data_.size()) {
    return Result::kLimit;
  }
  data_.append(command.data);
  ++next_index_;
  return command.last ? Result::kComplete : Result::kIncomplete;
}

std::string DevToolsAssembler::TakeMessage() {
  next_index_ = 0;
  return std::exchange(data_, {});
}

}  // namespace cm_browser
