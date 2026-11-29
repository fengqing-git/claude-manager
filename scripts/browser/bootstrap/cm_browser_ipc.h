// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef CHROME_COMMON_CM_BROWSER_IPC_H_
#define CHROME_COMMON_CM_BROWSER_IPC_H_

#include <optional>
#include <string>
#include <string_view>

#include "base/time/time.h"
#include "mojo/public/cpp/platform/platform_handle.h"

namespace cm_browser {

std::optional<mojo::PlatformHandle> AdoptConnectedEndpoint(std::string_view text);
bool AreDifferentEndpoints(const mojo::PlatformHandle& first,
                           const mojo::PlatformHandle& second);
bool ValidatePrivateDebugPipes(std::string_view text,
                               const mojo::PlatformHandle& control,
                               const mojo::PlatformHandle& network);
std::optional<std::string> ReadControlFrame(
    const mojo::PlatformHandle& endpoint,
    base::TimeDelta timeout);

}  // namespace cm_browser

#endif
