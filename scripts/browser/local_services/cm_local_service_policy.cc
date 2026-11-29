// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "net/base/cm_local_service_policy.h"

#include <algorithm>
#include <set>
#include <utility>

namespace net::cm_local_services {
namespace {

bool WebScheme(std::string_view scheme) {
  return scheme == "http" || scheme == "https" || scheme == "ws" ||
         scheme == "wss";
}

bool ValidPorts(const std::vector<uint16_t>& ports) {
  return ports.size() <= 64 &&
         std::none_of(ports.begin(), ports.end(),
                      [](uint16_t port) { return port == 0; }) &&
         std::set<uint16_t>(ports.begin(), ports.end()).size() == ports.size();
}

}  // namespace

HostKind ClassifyHost(std::string_view host) {
  if (host == "localhost" || host == "127.0.0.1") {
    return HostKind::kGuest;
  }
  if (host == "host.cm.localhost") {
    return HostKind::kHost;
  }
  if (host == "localhost." || host.ends_with(".localhost") ||
      host.ends_with(".localhost.") || host.starts_with("127.") ||
      host == "[::1]" || host == "::1") {
    return HostKind::kForbiddenLocal;
  }
  return HostKind::kExternal;
}

std::optional<Endpoint> LocalEndpoint(const Origin& origin) {
  if (origin.opaque || origin.credentials || !WebScheme(origin.scheme) ||
      origin.port == 0) {
    return std::nullopt;
  }
  switch (ClassifyHost(origin.host)) {
    case HostKind::kGuest:
      return Endpoint{Target::kGuest, origin.port};
    case HostKind::kHost:
      return Endpoint{Target::kHost, origin.port};
    default:
      return std::nullopt;
  }
}

Policy::Policy() = default;
Policy::~Policy() = default;

bool Policy::Apply(const Snapshot& snapshot) {
  std::lock_guard guard(lock_);
  required_ = true;
  if (snapshot.revision == 0 || snapshot.revision > 2147483647u ||
      snapshot.revision < snapshot_.revision ||
      snapshot.guest_ports.size() + snapshot.host_ports.size() > 64 ||
      !ValidPorts(snapshot.guest_ports) || !ValidPorts(snapshot.host_ports)) {
    valid_ = false;
    snapshot_.guest_ports.clear();
    snapshot_.host_ports.clear();
    return false;
  }
  Snapshot sorted = snapshot;
  std::sort(sorted.guest_ports.begin(), sorted.guest_ports.end());
  std::sort(sorted.host_ports.begin(), sorted.host_ports.end());
  if (snapshot.revision == snapshot_.revision &&
      (!valid_ || sorted.guest_ports != snapshot_.guest_ports ||
       sorted.host_ports != snapshot_.host_ports)) {
    valid_ = false;
    snapshot_.guest_ports.clear();
    snapshot_.host_ports.clear();
    return false;
  }
  snapshot_ = std::move(sorted);
  valid_ = true;
  return true;
}

void Policy::RequireConfiguration() {
  std::lock_guard guard(lock_);
  required_ = true;
}

bool Policy::Required() const {
  std::lock_guard guard(lock_);
  return required_;
}

void Policy::Revoke() {
  std::lock_guard guard(lock_);
  valid_ = false;
  snapshot_.guest_ports.clear();
  snapshot_.host_ports.clear();
}

Snapshot Policy::Read() const {
  std::lock_guard guard(lock_);
  return snapshot_;
}

bool Policy::AllowsLocked(Endpoint endpoint) const {
  if (!valid_ || endpoint.port == 0) {
    return false;
  }
  const auto& ports = endpoint.target == Target::kGuest ? snapshot_.guest_ports
                                                        : snapshot_.host_ports;
  return std::binary_search(ports.begin(), ports.end(), endpoint.port);
}

bool Policy::AllowsOriginLocked(const Origin& origin) const {
  auto endpoint = LocalEndpoint(origin);
  return endpoint && AllowsLocked(*endpoint);
}

bool Policy::Allows(Endpoint endpoint) const {
  std::lock_guard guard(lock_);
  return AllowsLocked(endpoint);
}

uint32_t Policy::CaptureOperationRevision(
    const Origin& scope,
    const std::optional<Origin>& destination) const {
  std::lock_guard guard(lock_);
  if (!required_ ||
      (ClassifyHost(scope.host) == HostKind::kExternal &&
       (!destination ||
        ClassifyHost(destination->host) == HostKind::kExternal))) {
    return 0;
  }
  return valid_ ? snapshot_.revision : 2147483648u;
}

bool Policy::CanCompleteOperation(uint32_t revision) const {
  std::lock_guard guard(lock_);
  return revision == 0 || (valid_ && revision == snapshot_.revision);
}

Decision Policy::Evaluate(const RequestContext& request) const {
  const auto kind = ClassifyHost(request.destination.host);
  if (kind == HostKind::kExternal) {
    return Decision::kNotLocal;
  }
  std::lock_guard guard(lock_);
  if (kind == HostKind::kForbiddenLocal ||
      !AllowsOriginLocked(request.destination)) {
    return Decision::kBlock;
  }
  for (const auto& hop : request.redirect_chain) {
    if (!AllowsOriginLocked(hop)) {
      return Decision::kBlock;
    }
  }
  if (request.kind == ContextKind::kNavigation && request.trusted_navigation) {
    return Decision::kAllow;
  }
  if (!request.initiator || !AllowsOriginLocked(*request.initiator)) {
    return Decision::kBlock;
  }
  if (request.kind == ContextKind::kBackgroundWorker && !request.top_frame) {
    return Decision::kAllow;
  }
  return request.top_frame && AllowsOriginLocked(*request.top_frame)
             ? Decision::kAllow
             : Decision::kBlock;
}

Decision Policy::BackgroundOperation(
    const Origin& scope,
    const std::optional<Origin>& top_frame) const {
  if (ClassifyHost(scope.host) == HostKind::kExternal) {
    return Decision::kNotLocal;
  }
  std::lock_guard guard(lock_);
  if (!AllowsOriginLocked(scope) ||
      (top_frame && !AllowsOriginLocked(*top_frame))) {
    return Decision::kBlock;
  }
  return Decision::kAllow;
}

Policy& CurrentPolicy() {
  // Process-lifetime state is also read by worker threads during shutdown.
  static Policy* const policy = new Policy;
  return *policy;
}

}  // namespace net::cm_local_services
