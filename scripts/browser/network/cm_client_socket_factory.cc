// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "services/network/cm_client_socket_factory.h"

#include <utility>

#include "net/base/cm_local_service_policy.h"
#include "net/base/host_port_pair.h"
#include "net/base/network_anonymization_key.h"
#include "net/base/schemeful_site.h"
#include "net/http/http_network_session.h"
#include "net/socket/client_socket_pool_manager.h"
#include "net/socket/ssl_client_socket.h"
#include "services/network/cm_denied_datagram_socket.h"
#include "services/network/cm_transport_client_socket.h"
#include "url/gurl.h"

namespace network::cm {
namespace {

bool LocalTopFrame(const net::NetworkAnonymizationKey& key) {
  const auto& site = key.GetTopFrameSite();
  if (!site) {
    return false;
  }
  for (const char* scheme : {"http", "https"}) {
    for (const char* host : {"localhost", "127.0.0.1", "host.cm.localhost"}) {
      if (*site ==
          net::SchemefulSite(GURL(std::string(scheme) + "://" + host))) {
        return true;
      }
    }
  }
  return false;
}

// Every managed context shares the broker's connection limit, so Chromium's
// pools must stall and close idle sockets well before the broker refuses.
// Pools read these when they are created, after the factory exists.
void LimitSocketPools() {
  using Pool = net::HttpNetworkSession::SocketPoolType;
  using Manager = net::ClientSocketPoolManager;
  Manager::set_socket_soft_cap_per_pool_for_test(Pool::kNormal,
                                                 kNormalPoolSockets);
  Manager::set_max_sockets_per_group_for_test(Pool::kWebSocket,
                                              kWebSocketPoolSockets);
  Manager::set_socket_soft_cap_per_pool_for_test(Pool::kWebSocket,
                                                 kWebSocketPoolSockets);
}

}  // namespace

ClientSocketFactory::ClientSocketFactory(scoped_refptr<BrokerClient> client)
    : client_(std::move(client)) {
  LimitSocketPools();
}
ClientSocketFactory::~ClientSocketFactory() = default;

std::unique_ptr<net::DatagramClientSocket>
ClientSocketFactory::CreateDatagramClientSocket(net::DatagramSocket::BindType,
                                                net::handles::NetworkHandle,
                                                net::NetLog* net_log,
                                                const net::NetLogSource&) {
  return std::make_unique<DeniedDatagramSocket>(net_log);
}

std::unique_ptr<net::TransportClientSocket>
ClientSocketFactory::CreateTransportClientSocket(
    const net::AddressList& addresses,
    net::handles::NetworkHandle target_network,
    std::unique_ptr<net::SocketPerformanceWatcher>,
    net::NetworkQualityEstimator*,
    net::NetLog* net_log,
    const net::NetLogSource&) {
  return std::make_unique<TransportClientSocket>(
      client_, addresses, net_log,
      target_network == net::handles::kInvalidNetworkHandle);
}

std::unique_ptr<net::TransportClientSocket>
ClientSocketFactory::CreateTransportClientSocketForDestination(
    const net::HostPortPair& destination,
    const net::NetworkAnonymizationKey& key,
    const net::AddressList& addresses,
    net::handles::NetworkHandle target_network,
    std::unique_ptr<net::SocketPerformanceWatcher> watcher,
    net::NetworkQualityEstimator* estimator,
    net::NetLog* net_log,
    const net::NetLogSource& source) {
  namespace local = net::cm_local_services;
  const auto kind = local::ClassifyHost(destination.host());
  if (kind == local::HostKind::kExternal) {
    return CreateTransportClientSocket(addresses, target_network,
                                       std::move(watcher), estimator, net_log,
                                       source);
  }
  const local::Endpoint endpoint{kind == local::HostKind::kHost
                                     ? local::Target::kHost
                                     : local::Target::kGuest,
                                 destination.port()};
  const bool allowed = kind != local::HostKind::kForbiddenLocal &&
                       target_network == net::handles::kInvalidNetworkHandle &&
                       LocalTopFrame(key) &&
                       local::CurrentPolicy().Allows(endpoint);
  return std::make_unique<TransportClientSocket>(client_, addresses, net_log,
                                                 allowed, endpoint);
}

std::unique_ptr<net::SSLClientSocket>
ClientSocketFactory::CreateSSLClientSocket(
    net::SSLClientContext* context,
    std::unique_ptr<net::StreamSocket> stream_socket,
    const net::HostPortPair& host_and_port,
    const net::SSLConfig& ssl_config) {
  return context->CreateSSLClientSocket(std::move(stream_socket), host_and_port,
                                        ssl_config);
}

}  // namespace network::cm
