// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef THIRD_PARTY_BLINK_RENDERER_CORE_LOADER_CM_LOCAL_SERVICE_FETCH_H_
#define THIRD_PARTY_BLINK_RENDERER_CORE_LOADER_CM_LOCAL_SERVICE_FETCH_H_

#include <utility>
#include <memory>

#include "base/functional/callback.h"
#include "base/functional/callback_helpers.h"
#include "net/base/cm_local_service_operation.h"
#include "net/base/cm_local_service_url.h"
#include "third_party/blink/renderer/core/dom/document.h"
#include "third_party/blink/renderer/core/execution_context/execution_context.h"
#include "third_party/blink/renderer/core/frame/local_dom_window.h"
#include "third_party/blink/renderer/platform/weborigin/kurl.h"
#include "third_party/blink/renderer/platform/weborigin/security_origin.h"
#include "third_party/blink/renderer/platform/heap/persistent.h"
#include "third_party/blink/renderer/platform/wtf/functional.h"

namespace blink {

inline bool CmLocalRequestAllowed(const KURL& destination,
                                  const SecurityOrigin* initiator,
                                  const SecurityOrigin* top_frame,
                                  bool background_worker,
                                  const KURL* original_url = nullptr) {
  namespace local = net::cm_local_services;
  auto& policy = local::CurrentPolicy();
  if (!policy.Required()) {
    return true;
  }
  local::RequestContext request;
  request.destination = local::FromUrl(GURL(destination));
  if (initiator) {
    request.initiator = local::FromOrigin(initiator->ToUrlOrigin());
  }
  if (top_frame) {
    request.top_frame = local::FromOrigin(top_frame->ToUrlOrigin());
  }
  request.kind = background_worker ? local::ContextKind::kBackgroundWorker
                                   : local::ContextKind::kDocument;
  if (original_url) {
    request.redirect_chain.push_back(local::FromUrl(GURL(*original_url)));
  }
  return policy.Evaluate(request) != local::Decision::kBlock;
}

inline bool CmLocalStateAllowed(ExecutionContext* context) {
  namespace local = net::cm_local_services;
  auto& policy = local::CurrentPolicy();
  if (!policy.Required()) {
    return true;
  }
  if (!context || !context->GetSecurityOrigin()) {
    return false;
  }
  const auto scope =
      local::FromOrigin(context->GetSecurityOrigin()->ToUrlOrigin());
  std::optional<local::Origin> top;
  if (auto* window = DynamicTo<LocalDOMWindow>(context)) {
    auto origin = window->document()->TopFrameOrigin();
    if (!origin) {
      return local::ClassifyHost(scope.host) == local::HostKind::kExternal;
    }
    top = local::FromOrigin(origin->ToUrlOrigin());
  }
  return policy.BackgroundOperation(scope, top) != local::Decision::kBlock;
}

inline bool CmLocalCacheRequestAllowed(ExecutionContext* context,
                                       const KURL* destination) {
  if (!CmLocalStateAllowed(context)) {
    return false;
  }
  if (!destination || !context) {
    return true;
  }
  const SecurityOrigin* top = nullptr;
  scoped_refptr<const SecurityOrigin> kept_top;
  if (auto* window = DynamicTo<LocalDOMWindow>(context)) {
    kept_top = window->document()->TopFrameOrigin();
    top = kept_top.get();
  }
  return CmLocalRequestAllowed(*destination, context->GetSecurityOrigin(), top,
                               context->IsWorkerGlobalScope());
}

class CmLocalCacheAccess {
 public:
  explicit CmLocalCacheAccess(ExecutionContext* context,
                              const KURL* destination = nullptr)
      : destination_(destination ? *destination : KURL()),
        has_destination_(destination != nullptr) {
    namespace local = net::cm_local_services;
    local::Origin scope;
    if (context && context->GetSecurityOrigin()) {
      scope = local::FromOrigin(context->GetSecurityOrigin()->ToUrlOrigin());
    }
    operation_ = std::make_shared<local::ScopedOperation>(
        scope, destination ? std::make_optional(local::FromUrl(GURL(*destination)))
                           : std::nullopt, base::DoNothing());
    revision_ = operation_->revision();
  }

  uint32_t revision() const { return revision_; }

  bool IsAllowed(ExecutionContext* context) const {
    return context && !context->IsContextDestroyed() &&
           CmLocalCacheRequestAllowed(
               context, has_destination_ ? &destination_ : nullptr) &&
           operation_->IsAllowed();
  }

  bool AllowsURL(ExecutionContext* context, const KURL& url) const {
    return IsAllowed(context) && CmLocalCacheRequestAllowed(context, &url) &&
           operation_->IsAllowed();
  }

  bool AllowsCacheEntry(ExecutionContext* context,
                        const std::optional<KURL>& key) const {
    if (!IsAllowed(context)) { return false; }
    if (!key && revision_ == 0) { return true; }
    return key && key->IsValid() && key->ProtocolIsInHttpFamily() &&
           AllowsURL(context, *key);
  }

  template <typename Resolver>
  bool Check(Resolver* resolver) const {
    auto* context = resolver->GetExecutionContext();
    if (!context || context->IsContextDestroyed() ||
        !resolver->GetScriptState()->ContextIsValid()) {
      return false;
    }
    if (!IsAllowed(context)) {
      resolver->RejectWithSecurityError("Local service access is not allowed",
                                        "Local service access is not allowed");
      return false;
    }
    return true;
  }

  template <typename Resolver>
  base::OnceClosure Guard(Resolver* resolver,
                          base::OnceClosure continuation) const {
    return blink::BindOnce(
        [](CmLocalCacheAccess access, Resolver* resolver,
           base::OnceClosure continuation) {
          if (access.Check(resolver)) {
            std::move(continuation).Run();
          }
        },
        *this, WrapPersistent(resolver), std::move(continuation));
  }

  template <typename Resolver, typename URLs>
  bool CheckURLs(Resolver* resolver, const URLs& urls) const {
    if (!Check(resolver)) {
      return false;
    }
    for (const KURL& url : urls) {
      if (!CmLocalCacheRequestAllowed(resolver->GetExecutionContext(), &url)) {
        resolver->RejectWithSecurityError("Local service access is not allowed",
                                          "Local service access is not allowed");
        return false;
      }
    }
    return Check(resolver);
  }

  template <typename Resolver>
  bool CheckCacheEntry(Resolver* resolver,
                       const std::optional<KURL>& key) const {
    if (!Check(resolver)) {
      return false;
    }
    if (!AllowsCacheEntry(resolver->GetExecutionContext(), key)) {
      resolver->RejectWithSecurityError("Local service access is not allowed",
                                        "Local service access is not allowed");
      return false;
    }
    return Check(resolver);
  }

 private:
  KURL destination_;
  bool has_destination_;
  uint32_t revision_ = 0;
  std::shared_ptr<net::cm_local_services::ScopedOperation> operation_;
};

}  // namespace blink

#endif  // THIRD_PARTY_BLINK_RENDERER_CORE_LOADER_CM_LOCAL_SERVICE_FETCH_H_
