// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef NET_BASE_CM_LOCAL_SERVICE_OPERATION_H_
#define NET_BASE_CM_LOCAL_SERVICE_OPERATION_H_

#include <cstdint>
#include <optional>

#include "base/functional/callback.h"
#include "base/memory/scoped_refptr.h"
#include "net/base/cm_local_service_policy.h"
#include "net/base/net_export.h"

namespace net::cm_local_services {

class OperationEntry;

// Tracks revocation, not permission: callers still validate their request.
// The cancellation runs synchronously on the registering sequence. Captures
// must support cross-thread destruction (WeakPtr/CrossThreadWeakPersistent).
class NET_EXPORT ScopedOperation {
 public:
  ScopedOperation(Origin scope,
                  std::optional<Origin> destination,
                  base::OnceClosure cancel,
                  std::optional<uint32_t> expected_revision = std::nullopt);
  ~ScopedOperation();
  ScopedOperation(const ScopedOperation&) = delete;
  ScopedOperation& operator=(const ScopedOperation&) = delete;

  bool IsAllowed() const;
  uint32_t revision() const { return revision_; }

 private:
  uint32_t revision_ = 2147483648u;
  bool allowed_ = false;
  scoped_refptr<OperationEntry> entry_;
};

// Called after Apply/Revoke releases its mutex. The caller sequence receives
// success only after every stale local operation has cancelled or died.
NET_EXPORT void CancelStaleOperations(base::OnceCallback<void(bool)> done);

}  // namespace net::cm_local_services

#endif  // NET_BASE_CM_LOCAL_SERVICE_OPERATION_H_
