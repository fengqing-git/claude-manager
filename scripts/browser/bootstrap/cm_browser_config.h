// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef CHROME_COMMON_CM_BROWSER_CONFIG_H_
#define CHROME_COMMON_CM_BROWSER_CONFIG_H_

#include <array>
#include <cstdint>
#include <optional>
#include <string>
#include <string_view>

#include "url/gurl.h"

namespace cm_browser {

struct Configuration {
  std::string account;
  std::string name;
  std::string color;
  std::array<uint8_t, 32> seed = {};
  unsigned algorithm_version = 1;
  std::string raw_url;
  std::string language;
  std::string ui_language;
  std::string timezone;
  std::optional<double> geo_latitude;
  std::optional<double> geo_longitude;
  std::optional<double> geo_accuracy;
  GURL url;
};

struct ControlCommand {
  bool close = false;
  GURL url;
};

std::optional<Configuration> ParseConfiguration(std::string_view json);
bool CompleteConfiguration(Configuration& configuration);
std::optional<ControlCommand> ParseControlCommand(std::string_view json);

}  // namespace cm_browser

#endif
