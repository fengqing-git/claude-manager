// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef CHROME_COMMON_CM_BROWSER_MODE_H_
#define CHROME_COMMON_CM_BROWSER_MODE_H_

#include <array>
#include <cstdint>
#include <optional>
#include <string>

#include "mojo/public/cpp/platform/platform_handle.h"
#include "url/gurl.h"

namespace cm_browser {

bool Initialize();
bool CompleteInitialization();
bool IsManaged();
const std::array<uint8_t, 32>& FingerprintSeed();
unsigned FingerprintAlgorithm();
mojo::PlatformHandle TakeNetworkEndpoint();
mojo::PlatformHandle TakeControlEndpoint();
const GURL& InitialUrl();
const std::string& AccountName();
const std::string& Color();
const std::string& Language();
const std::string& InterfaceLanguage();
const std::string& Timezone();
std::optional<std::array<double, 3>> Geolocation();

}  // namespace cm_browser

#endif
