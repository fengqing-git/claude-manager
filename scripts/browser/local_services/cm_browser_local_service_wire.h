// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef CHROME_COMMON_CM_BROWSER_LOCAL_SERVICE_WIRE_H_
#define CHROME_COMMON_CM_BROWSER_LOCAL_SERVICE_WIRE_H_

#include <cstdint>
#include <optional>
#include <string>
#include <string_view>

#include "base/values.h"
#include "net/base/cm_local_service_policy.h"

namespace cm_browser {

struct LocalServiceCommand {
  uint32_t id = 0;
  net::cm_local_services::Snapshot snapshot;
};

std::optional<net::cm_local_services::Snapshot> ReadLocalServiceSnapshot(
    const base::DictValue& object);
std::optional<LocalServiceCommand> ParseLocalServiceCommand(
    std::string_view frame);
std::string LocalServiceReply(uint32_t id, uint32_t revision, bool applied);

}  // namespace cm_browser

#endif  // CHROME_COMMON_CM_BROWSER_LOCAL_SERVICE_WIRE_H_
