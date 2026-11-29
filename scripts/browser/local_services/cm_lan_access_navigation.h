// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef CHROME_BROWSER_CM_LAN_ACCESS_NAVIGATION_H_
#define CHROME_BROWSER_CM_LAN_ACCESS_NAVIGATION_H_

namespace content {
class NavigationThrottleRegistry;
}  // namespace content

namespace cm_browser {

// Explains a local-network address refused while the account's LAN switch is
// off, instead of Chromium's generic blocked page.
void AddLanAccessNavigationThrottle(
    content::NavigationThrottleRegistry& registry);

}  // namespace cm_browser

#endif  // CHROME_BROWSER_CM_LAN_ACCESS_NAVIGATION_H_
