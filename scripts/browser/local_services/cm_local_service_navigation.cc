// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "chrome/browser/cm_local_service_navigation.h"

#include "base/check.h"
#include "content/public/browser/commit_deferring_condition.h"
#include "content/public/browser/navigation_handle.h"
#include "content/public/browser/navigation_throttle.h"
#include "content/public/browser/navigation_throttle_registry.h"
#include "content/public/browser/render_frame_host.h"
#include "content/public/browser/web_contents.h"
#include "net/base/cm_local_service_url.h"

namespace cm_browser {
namespace {

bool Allowed(content::NavigationHandle& navigation) {
  namespace local = net::cm_local_services;
  auto& policy = local::CurrentPolicy();
  if (!policy.Required()) {
    return true;
  }
  local::RequestContext request;
  request.destination = local::FromUrl(navigation.GetURL());
  request.kind = local::ContextKind::kNavigation;
  request.trusted_navigation = navigation.IsCmLocalBrowserNavigation();
  if (navigation.GetInitiatorOrigin()) {
    request.initiator = local::FromOrigin(*navigation.GetInitiatorOrigin());
  }
  auto* parent = navigation.GetParentFrameOrOuterDocument();
  if (parent) {
    request.top_frame = local::FromOrigin(
        parent->GetOutermostMainFrame()->GetLastCommittedOrigin());
  } else if (auto* contents = navigation.GetWebContents()) {
    if (auto* top = contents->GetPrimaryMainFrame()) {
      request.top_frame = local::FromOrigin(top->GetLastCommittedOrigin());
    }
  }
  for (const auto& hop : navigation.GetRedirectChain()) {
    request.redirect_chain.push_back(local::FromUrl(hop));
  }
  return policy.Evaluate(request) != local::Decision::kBlock;
}

class Throttle final : public content::NavigationThrottle {
 public:
  explicit Throttle(content::NavigationThrottleRegistry& registry)
      : content::NavigationThrottle(registry) {}

  ThrottleCheckResult WillStartRequest() override { return Check(); }
  ThrottleCheckResult WillRedirectRequest() override { return Check(); }
  ThrottleCheckResult WillProcessResponse() override { return Check(); }
  ThrottleCheckResult WillCommitWithoutUrlLoader() override { return Check(); }
  const char* GetNameForLogging() override { return "CmLocalServices"; }

 private:
  ThrottleCheckResult Check() {
    return Allowed(*navigation_handle())
               ? ThrottleCheckResult(PROCEED)
               : ThrottleCheckResult(CANCEL, net::ERR_NETWORK_ACCESS_DENIED);
  }
};

class CommitCondition final : public content::CommitDeferringCondition {
 public:
  explicit CommitCondition(content::NavigationHandle& navigation)
      : content::CommitDeferringCondition(navigation) {}

  Result WillCommitNavigation(base::OnceClosure) override {
    auto& navigation = GetNavigationHandle();
    if (navigation.GetNetErrorCode() == net::ERR_NETWORK_ACCESS_DENIED) {
      const auto origin = navigation.GetOriginToCommit();
      if (origin && origin->opaque()) {
        // Preserve the denial on Chromium's opaque error document.
        return Result::kProceed;
      }
    }
    if (Allowed(navigation)) {
      return Result::kProceed;
    }
    auto* contents = GetNavigationHandle().GetWebContents();
    CHECK(contents);
    // Stop synchronously cancels this navigation and may delete this object.
    contents->Stop();
    return Result::kCancelled;
  }

  const char* TraceEventName() const override {
    return "CmLocalServicesCommitCondition";
  }
};

}  // namespace

void AddLocalServiceNavigationThrottle(
    content::NavigationThrottleRegistry& registry) {
  if (net::cm_local_services::CurrentPolicy().Required()) {
    registry.AddThrottle(std::make_unique<Throttle>(registry));
  }
}

std::unique_ptr<content::CommitDeferringCondition> LocalServiceCommitCondition(
    content::NavigationHandle& navigation) {
  if (!net::cm_local_services::CurrentPolicy().Required()) {
    return nullptr;
  }
  return std::make_unique<CommitCondition>(navigation);
}

}  // namespace cm_browser
