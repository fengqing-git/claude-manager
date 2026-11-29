// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef CHROME_COMMON_CM_BROWSER_GEOLOCATION_H_
#define CHROME_COMMON_CM_BROWSER_GEOLOCATION_H_

#include <array>
#include <memory>
#include <optional>

#include "services/device/public/cpp/geolocation/location_provider.h"

namespace cm_browser {

std::unique_ptr<device::LocationProvider> CreateAccountGeolocationProvider(
    std::optional<std::array<double, 3>> position);

}  // namespace cm_browser

#endif
