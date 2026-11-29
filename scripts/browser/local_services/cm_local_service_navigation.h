// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef CHROME_BROWSER_CM_LOCAL_SERVICE_NAVIGATION_H_
#define CHROME_BROWSER_CM_LOCAL_SERVICE_NAVIGATION_H_

#include <memory>

namespace content {
class CommitDeferringCondition;
class NavigationHandle;
class NavigationThrottleRegistry;
}  // namespace content

namespace cm_browser {

void AddLocalServiceNavigationThrottle(
    content::NavigationThrottleRegistry& registry);
std::unique_ptr<content::CommitDeferringCondition> LocalServiceCommitCondition(
    content::NavigationHandle& navigation);

}  // namespace cm_browser

#endif  // CHROME_BROWSER_CM_LOCAL_SERVICE_NAVIGATION_H_
