// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef NET_BASE_CM_LOCAL_SERVICE_POLICY_H_
#define NET_BASE_CM_LOCAL_SERVICE_POLICY_H_

#include <cstdint>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

#if defined(CM_LOCAL_SERVICES_STANDALONE)
#define CM_LOCAL_SERVICES_EXPORT
#else
#include "net/base/net_export.h"
#define CM_LOCAL_SERVICES_EXPORT NET_EXPORT
#endif

namespace net::cm_local_services {

enum class Target { kGuest, kHost };
enum class HostKind { kExternal, kGuest, kHost, kForbiddenLocal };
enum class Decision { kNotLocal, kAllow, kBlock };
enum class ContextKind { kNavigation, kDocument, kBackgroundWorker };

struct Endpoint {
  Target target;
  uint16_t port;
  bool operator==(const Endpoint&) const = default;
};

// The adapters construct these from GURL / url::Origin, never from HTTP
// headers.
struct Origin {
  std::string scheme;
  std::string host;
  uint16_t port = 0;
  bool opaque = true;
  bool credentials = false;
};

struct RequestContext {
  Origin destination;
  std::optional<Origin> initiator;
  std::optional<Origin> top_frame;
  std::vector<Origin> redirect_chain;
  ContextKind kind = ContextKind::kDocument;
  bool trusted_navigation = false;
};

struct Snapshot {
  uint32_t revision = 0;
  std::vector<uint16_t> guest_ports;
  std::vector<uint16_t> host_ports;
};

CM_LOCAL_SERVICES_EXPORT HostKind ClassifyHost(std::string_view canonical_host);
CM_LOCAL_SERVICES_EXPORT std::optional<Endpoint> LocalEndpoint(
    const Origin& origin);

class CM_LOCAL_SERVICES_EXPORT Policy {
 public:
  Policy();
  ~Policy();
  Policy(const Policy&) = delete;
  Policy& operator=(const Policy&) = delete;

  // Identical revisions are idempotent; conflicting or stale updates revoke.
  bool Apply(const Snapshot& snapshot);
  void RequireConfiguration();
  bool Required() const;
  void Revoke();
  Snapshot Read() const;
  Decision Evaluate(const RequestContext& request) const;
  Decision BackgroundOperation(const Origin& scope,
                               const std::optional<Origin>& top_frame) const;
  bool Allows(Endpoint endpoint) const;
  uint32_t CaptureOperationRevision(
      const Origin& scope,
      const std::optional<Origin>& destination = std::nullopt) const;
  bool CanCompleteOperation(uint32_t revision) const;

 private:
  bool AllowsLocked(Endpoint endpoint) const;
  bool AllowsOriginLocked(const Origin& origin) const;

  mutable std::mutex lock_;
  Snapshot snapshot_;
  bool valid_ = false;
  bool required_ = false;
};

CM_LOCAL_SERVICES_EXPORT Policy& CurrentPolicy();

}  // namespace net::cm_local_services

#endif  // NET_BASE_CM_LOCAL_SERVICE_POLICY_H_
