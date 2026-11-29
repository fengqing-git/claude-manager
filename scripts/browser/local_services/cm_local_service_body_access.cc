// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "third_party/blink/renderer/core/loader/cm_local_service_body_access.h"

#include <utility>

#include "base/functional/bind.h"
#include "net/base/cm_local_service_url.h"
#include "third_party/blink/renderer/bindings/core/v8/v8_binding_for_core.h"
#include "third_party/blink/renderer/bindings/core/v8/worker_or_worklet_script_controller.h"
#include "third_party/blink/renderer/core/dom/abort_controller.h"
#include "third_party/blink/renderer/core/dom/abort_signal.h"
#include "third_party/blink/renderer/core/execution_context/execution_context.h"
#include "third_party/blink/renderer/core/loader/cm_local_service_fetch.h"
#include "third_party/blink/renderer/core/workers/worker_or_worklet_global_scope.h"
#include "third_party/blink/renderer/platform/bindings/script_state.h"
#include "third_party/blink/renderer/platform/heap/cross_thread_persistent.h"
#include "third_party/blink/renderer/platform/heap/visitor.h"
#include "third_party/blink/renderer/platform/weborigin/security_origin.h"

namespace blink {

CmLocalBodyAccess* CmLocalBodyAccess::Create(
    ExecutionContext* context,
    const KURL& key,
    std::optional<uint32_t> expected_revision) {
  namespace local = net::cm_local_services;
  if (!context) {
    return nullptr;
  }
  auto scope = local::FromOrigin(context->GetSecurityOrigin()->ToUrlOrigin());
  auto destination = local::FromUrl(GURL(key));
  if (local::CurrentPolicy().CaptureOperationRevision(scope, destination) ==
          0 &&
      (!expected_revision || *expected_revision == 0)) {
    return nullptr;
  }
  auto* access = MakeGarbageCollected<CmLocalBodyAccess>(context, key);
  access->operation_ = std::make_unique<local::ScopedOperation>(
      std::move(scope), std::move(destination),
      base::BindOnce(
          [](CrossThreadPersistent<CmLocalBodyAccess> access) {
            if (access) {
              access->Abort();
            }
          },
          WrapCrossThreadWeakPersistent(access)),
      expected_revision);
  if (!access->IsAllowed()) {
    access->Abort();
  }
  return access;
}

CmLocalBodyAccess::CmLocalBodyAccess(ExecutionContext* context, const KURL& key)
    : context_(context),
      controller_(MakeGarbageCollected<AbortController>(
          MakeGarbageCollected<AbortSignal>(
              context,
              AbortSignal::SignalType::kController))),
      key_(key) {}

CmLocalBodyAccess::~CmLocalBodyAccess() = default;

AbortSignal* CmLocalBodyAccess::Signal() const {
  return controller_->signal();
}

bool CmLocalBodyAccess::IsAllowed() const {
  return context_ && !context_->IsContextDestroyed() &&
         CmLocalCacheRequestAllowed(context_, &key_) && operation_ &&
         operation_->IsAllowed();
}

void CmLocalBodyAccess::Abort() {
  if (!context_ || context_->IsContextDestroyed() || Signal()->aborted()) {
    return;
  }
  ScriptState* script_state = nullptr;
  if (auto* worker_scope =
          DynamicTo<WorkerOrWorkletGlobalScope>(context_.Get())) {
    auto* script = worker_scope->ScriptController();
    script_state = script ? script->GetScriptState() : nullptr;
  } else if (context_->IsWindow()) {
    script_state = ToScriptStateForMainWorld(context_.Get());
  }
  if (!script_state || !script_state->ContextIsValid()) {
    return;
  }
  ScriptState::Scope scope(script_state);
  controller_->abort(script_state);
}

void CmLocalBodyAccess::Trace(Visitor* visitor) const {
  visitor->Trace(context_);
  visitor->Trace(controller_);
}

}  // namespace blink
