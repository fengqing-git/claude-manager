// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef THIRD_PARTY_BLINK_RENDERER_CORE_LOADER_CM_LOCAL_SERVICE_BODY_ACCESS_H_
#define THIRD_PARTY_BLINK_RENDERER_CORE_LOADER_CM_LOCAL_SERVICE_BODY_ACCESS_H_

#include <memory>
#include <optional>

#include "net/base/cm_local_service_operation.h"
#include "third_party/blink/renderer/core/core_export.h"
#include "third_party/blink/renderer/platform/heap/garbage_collected.h"
#include "third_party/blink/renderer/platform/heap/member.h"
#include "third_party/blink/renderer/platform/weborigin/kurl.h"

namespace blink {
class AbortController;
class AbortSignal;
class ExecutionContext;

class CORE_EXPORT CmLocalBodyAccess final
    : public GarbageCollected<CmLocalBodyAccess> {
 public:
  static CmLocalBodyAccess* Create(
      ExecutionContext*,
      const KURL& key,
      std::optional<uint32_t> expected_revision = std::nullopt);
  CmLocalBodyAccess(ExecutionContext*, const KURL&);
  ~CmLocalBodyAccess();
  AbortSignal* Signal() const;
  bool IsAllowed() const;
  void Trace(Visitor*) const;

 private:
  void Abort();
  Member<ExecutionContext> context_;
  Member<AbortController> controller_;
  KURL key_;
  std::unique_ptr<net::cm_local_services::ScopedOperation> operation_;
};
}  // namespace blink

#endif  // THIRD_PARTY_BLINK_RENDERER_CORE_LOADER_CM_LOCAL_SERVICE_BODY_ACCESS_H_
