// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "chrome/browser/cm_lan_access_navigation.h"

#include <memory>
#include <string>

#include "chrome/browser/browser_process.h"
#include "chrome/common/cm_browser_mode.h"
#include "chrome/common/cm_lan_access_page.h"
#include "content/public/browser/navigation_handle.h"
#include "content/public/browser/navigation_throttle.h"
#include "content/public/browser/navigation_throttle_registry.h"
#include "net/base/net_errors.h"
#include "url/gurl.h"

namespace cm_browser {
namespace {

class LanAccessThrottle final : public content::NavigationThrottle {
 public:
  explicit LanAccessThrottle(content::NavigationThrottleRegistry& registry)
      : content::NavigationThrottle(registry) {}

  ThrottleCheckResult WillFailRequest() override {
    auto* navigation = navigation_handle();
    const net::Error error = navigation->GetNetErrorCode();
    if (!ShouldShowLanAccessPage(error, navigation->GetResolveErrorInfo().error,
                                 navigation->IsInPrimaryMainFrame())) {
      return ThrottleCheckResult(PROCEED);
    }
    const std::string language = LanAccessPageLanguage(
        InterfaceLanguage(), g_browser_process
                                 ? g_browser_process->GetApplicationLocale()
                                 : std::string());
    // Keep the navigation's own error: a different code may need a different
    // error page process, which Chromium refuses at this point.
    return ThrottleCheckResult(
        CANCEL, error,
        LanAccessPage(navigation->GetURL().host(), language,
                      "ERR_BLOCKED_BY_LOCAL_NETWORK_ACCESS_CHECKS"));
  }

  const char* GetNameForLogging() override { return "CmLanAccess"; }
};

}  // namespace

void AddLanAccessNavigationThrottle(
    content::NavigationThrottleRegistry& registry) {
  if (IsManaged()) {
    registry.AddThrottle(std::make_unique<LanAccessThrottle>(registry));
  }
}

}  // namespace cm_browser
