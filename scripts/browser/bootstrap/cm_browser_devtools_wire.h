// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef CHROME_COMMON_CM_BROWSER_DEVTOOLS_WIRE_H_
#define CHROME_COMMON_CM_BROWSER_DEVTOOLS_WIRE_H_

#include <cstddef>
#include <optional>
#include <string>
#include <string_view>

#include "base/memory/ref_counted.h"
#include "base/memory/scoped_refptr.h"
#include "base/synchronization/atomic_flag.h"

class GURL;

namespace cm_browser {

inline constexpr size_t kDevToolsChunkBytes = 32768;
inline constexpr size_t kDevToolsInputBytes = 4 * 1024 * 1024;
inline constexpr size_t kDevToolsInputBudget = 8 * 1024 * 1024;
inline constexpr size_t kDevToolsOutputBytes = 16 * 1024 * 1024;
inline constexpr size_t kDevToolsOutputBudget = 32 * 1024 * 1024;
inline constexpr size_t kDevToolsConnections = 8;
inline constexpr size_t kDevToolsGenerations = 4096;
// Shared by every connection and released only once the UI thread sees the
// write finish, so a whole burst (a page's replayed console and log) must
// fit; the byte budget bounds memory.
inline constexpr size_t kDevToolsOutputPackets = 16 * 1024;

enum class DevToolsOperation { kInvalid, kAttach, kDetach, kData };

struct DevToolsCommand {
  DevToolsOperation operation = DevToolsOperation::kInvalid;
  std::string generation;
  int index = 0;
  bool last = false;
  std::string data;
};

struct DevToolsPacket {
  std::string generation;
  std::string event;
  std::string data;
  scoped_refptr<base::RefCountedData<base::AtomicFlag>> cancelled;
};

// An invalid recognized envelope never falls through to browser open/close.
std::optional<DevToolsCommand> ParseDevToolsCommand(std::string_view frame);
std::string DevToolsDataFrame(std::string_view generation,
                              int index,
                              bool last,
                              std::string_view data);
std::string DevToolsNotice(std::string_view generation,
                           std::string_view event,
                           std::string_view reason);
std::optional<std::string> DevToolsRequestError(std::string_view message);
bool DevToolsMayAttachToURL(const GURL& url, bool is_webui);

class DevToolsAssembler {
 public:
  enum class Result { kIncomplete, kComplete, kInvalid, kLimit };
  Result Push(const DevToolsCommand& command, size_t remaining_budget);
  std::string TakeMessage();
  size_t buffered() const { return data_.size(); }

 private:
  int next_index_ = 0;
  std::string data_;
};

}  // namespace cm_browser

#endif
