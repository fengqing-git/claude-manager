// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "net/base/cm_local_service_policy.h"

#include <iostream>
#include <stdexcept>
#include <thread>

namespace local = net::cm_local_services;

namespace {

int checks = 0;

void Check(bool condition, const char* name) {
  if (!condition) {
    throw std::runtime_error(name);
  }
  ++checks;
}

local::Origin Origin(std::string host, uint16_t port = 3000) {
  return {"http", std::move(host), port, false, false};
}

local::RequestContext Navigation(local::Origin destination) {
  local::RequestContext request;
  request.destination = std::move(destination);
  request.kind = local::ContextKind::kNavigation;
  request.trusted_navigation = true;
  return request;
}

void PolicyChecks() {
  local::Policy policy;
  const auto guest = Origin("localhost");
  const auto host = Origin("host.cm.localhost");
  const auto outside = Origin("external.invalid", 443);
  Check(policy.Evaluate(Navigation(guest)) == local::Decision::kBlock,
        "unconfigured local navigation must fail closed");
  Check(policy.Evaluate(Navigation(outside)) == local::Decision::kNotLocal,
        "outside routes remain outside this policy");
  Check(policy.Apply({1, {3000, 5173}, {3000}}), "initial exact port policy");
  Check(policy.Evaluate(Navigation(guest)) == local::Decision::kAllow,
        "explicit guest navigation");
  Check(policy.Evaluate(Navigation(host)) == local::Decision::kAllow,
        "explicit host navigation");
  auto explicit_from_public = Navigation(guest);
  explicit_from_public.initiator = outside;
  explicit_from_public.top_frame = outside;
  Check(policy.Evaluate(explicit_from_public) == local::Decision::kAllow,
        "trusted user or MCP intent can navigate a public tab to local");
  auto unknown_navigation = Navigation(guest);
  unknown_navigation.trusted_navigation = false;
  Check(policy.Evaluate(unknown_navigation) == local::Decision::kBlock,
        "a null initiator is never sufficient navigation authority");
  Check(policy.Evaluate(Navigation(Origin("127.0.0.1"))) ==
            local::Decision::kAllow,
        "canonical loopback is guest");
  Check(policy.Evaluate(Navigation(Origin("host.cm.localhost", 5173))) ==
            local::Decision::kBlock,
        "host never inherits guest port permission");
  for (const char* name : {"127.0.0.2", "[::1]", "localhost.",
                           "other.localhost", "host.cm.localhost."}) {
    Check(policy.Evaluate(Navigation(Origin(name))) == local::Decision::kBlock,
          "other local aliases are not an automatic exception");
  }
  auto request = Navigation(guest);
  request.trusted_navigation = false;
  request.initiator = outside;
  request.top_frame = outside;
  Check(policy.Evaluate(request) == local::Decision::kBlock,
        "outside navigation cannot send to an enabled port");
  request.kind = local::ContextKind::kDocument;
  Check(policy.Evaluate(request) == local::Decision::kBlock,
        "outside fetch form image websocket cannot send to an enabled port");
  request.initiator = guest;
  Check(policy.Evaluate(request) == local::Decision::kBlock,
        "local frame under an outside top frame is denied");
  request.top_frame = guest;
  Check(policy.Evaluate(request) == local::Decision::kAllow,
        "an authorized local document can load its service");
  request.destination = host;
  Check(policy.Evaluate(request) == local::Decision::kAllow,
        "both source and destination ports are explicit");
  request.initiator = Origin("localhost", 4000);
  Check(policy.Evaluate(request) == local::Decision::kBlock,
        "an unpermitted source port is denied");
  request = Navigation(guest);
  request.redirect_chain = {outside};
  Check(policy.Evaluate(request) == local::Decision::kBlock,
        "a browser initiated outside redirect cannot enter local");
  request.redirect_chain = {guest, outside, guest};
  Check(policy.Evaluate(request) == local::Decision::kBlock,
        "leaving local loses the redirect route");
  request.redirect_chain = {guest, host};
  Check(policy.Evaluate(request) == local::Decision::kAllow,
        "all local redirect ports are explicit");
  request = Navigation(guest);
  request.destination.credentials = true;
  Check(policy.Evaluate(request) == local::Decision::kBlock,
        "credentials in a local URL are denied");
  request = Navigation(guest);
  request.destination.scheme = "file";
  Check(policy.Evaluate(request) == local::Decision::kBlock,
        "local routing is not a file protocol exception");
  request = Navigation(guest);
  request.kind = local::ContextKind::kBackgroundWorker;
  request.trusted_navigation = false;
  request.initiator = guest;
  Check(policy.Evaluate(request) == local::Decision::kAllow,
        "authorized service/shared worker with no top frame");
  request.initiator = outside;
  Check(policy.Evaluate(request) == local::Decision::kBlock,
        "an outside background worker is denied");
  Check(policy.BackgroundOperation(guest, std::nullopt) ==
            local::Decision::kAllow,
        "authorized offline cache and service worker operations");
  Check(policy.BackgroundOperation(guest, outside) == local::Decision::kBlock,
        "outside embedding cannot access local persistent state");
  Check(policy.Apply({2, {5173}, {3000}}), "revoke only the guest port");
  Check(policy.Evaluate(Navigation(guest)) == local::Decision::kBlock,
        "new navigation is denied after revocation even when cached");
  Check(policy.BackgroundOperation(guest, std::nullopt) ==
            local::Decision::kBlock,
        "new cached or synthetic worker requests are denied after revocation");
  Check(policy.Evaluate(Navigation(host)) == local::Decision::kAllow,
        "another explicit destination remains allowed");
  Check(!policy.Apply({2, {3000}, {3000}}), "stale policy update is refused");
  Check(policy.Evaluate(Navigation(host)) == local::Decision::kBlock,
        "malformed or stale updates fail closed");
  Check(!policy.Apply({3, {3000, 3000}, {}}), "duplicate ports are refused");
  Check(!policy.Apply({4, {0}, {}}), "port zero is refused");
  Check(policy.Apply({5, {3000}, {}}), "new valid generation can be applied");
  policy.Revoke();
  Check(policy.Evaluate(Navigation(guest)) == local::Decision::kBlock,
        "connection EOF revokes the policy");
  Check(policy.BackgroundOperation(outside, std::nullopt) ==
            local::Decision::kNotLocal,
        "outside workers remain governed by the original rules");
}

void IndependentAndConcurrentPolicies() {
  local::Policy first;
  local::Policy second;
  Check(first.Apply({1, {3000}, {}}), "first account permission");
  Check(second.Evaluate(Navigation(Origin("localhost"))) ==
            local::Decision::kBlock,
        "a separate account process does not inherit permission");
  std::thread reader([&] {
    for (int round = 0; round < 2000; ++round) {
      const auto snapshot = first.Read();
      if (snapshot.revision != 0 &&
          (snapshot.guest_ports.size() != 1 || !snapshot.host_ports.empty())) {
        std::terminate();
      }
    }
  });
  for (uint32_t revision = 2; revision < 200; ++revision) {
    Check(first.Apply({revision, {static_cast<uint16_t>(3000 + revision)}, {}}),
          "atomic worker-visible snapshot replacement");
  }
  reader.join();
}

void PendingOperationChecks() {
  local::Policy first;
  local::Policy second;
  const auto guest = Origin("localhost");
  const auto host = Origin("host.cm.localhost");
  const auto outside = Origin("external.invalid", 443);
  Check(first.Apply({1, {3000}, {3000}}), "pending first account setup");
  Check(second.Apply({1, {3000}, {3000}}), "pending second account setup");
  const auto pending_guest = first.CaptureOperationRevision(guest);
  const auto pending_host = first.CaptureOperationRevision(host);
  const auto pending_external = first.CaptureOperationRevision(outside, outside);
  const auto pending_second = second.CaptureOperationRevision(host);
  Check(first.CanCompleteOperation(pending_guest), "an active cached read may complete");
  Check(first.Apply({2, {}, {3000}}), "revoke source while other local port remains enabled");
  Check(!first.CanCompleteOperation(pending_guest), "old cached read cannot deliver after revocation");
  Check(!first.CanCompleteOperation(pending_host), "same account local pending reads share the revision fence");
  Check(first.CanCompleteOperation(pending_external), "ordinary external cached work is not cancelled");
  Check(second.CanCompleteOperation(pending_second), "another account pending work remains allowed");
  Check(first.Apply({3, {3000}, {3000}}), "re-enable does not revive pending reads");
  Check(!first.CanCompleteOperation(pending_guest), "a re-enabled endpoint cannot revive an old callback");
  Check(!first.CanCompleteOperation(pending_host), "a still-enabled endpoint cannot revive an old callback");
  Check(first.CanCompleteOperation(first.CaptureOperationRevision(guest)), "a new granted operation may complete");
  first.Revoke();
  Check(!first.CanCompleteOperation(first.CaptureOperationRevision(guest)), "a revoked or unconfigured local capture fails closed");
  Check(first.CanCompleteOperation(pending_external), "external pending callbacks survive connection revocation");
}

}  // namespace

int main() {
  try {
    PolicyChecks();
    IndependentAndConcurrentPolicies();
    PendingOperationChecks();
    std::cout << "{\"passed\":true,\"checks\":" << checks
              << ",\"suite\":\"native_policy_contract\","
                 "\"chromium_hooks_executed\":false}"
              << std::endl;
    return 0;
  } catch (const std::exception& error) {
    std::cerr << error.what() << std::endl;
    return 1;
  }
}
