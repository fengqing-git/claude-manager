// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef SERVICES_NETWORK_CM_CLIENT_SOCKET_FACTORY_H_
#define SERVICES_NETWORK_CM_CLIENT_SOCKET_FACTORY_H_

#include <cstddef>

#include "net/socket/client_socket_factory.h"
#include "services/network/cm_broker_client.h"
#include "services/network/cm_broker_protocol.h"

namespace network::cm {

// Chromium's own socket pool caps, kept below kMaxConnections so the pools
// stall and close idle sockets instead of reaching the broker limit. TCP pool
// size randomization may grow a pool to twice its soft cap.
inline constexpr size_t kNormalPoolSockets = 24;
inline constexpr size_t kWebSocketPoolSockets = 6;
static_assert(2 * (kNormalPoolSockets + kWebSocketPoolSockets) <
              kMaxConnections);

class COMPONENT_EXPORT(NETWORK_SERVICE) ClientSocketFactory final
    : public net::ClientSocketFactory {
 public:
  explicit ClientSocketFactory(scoped_refptr<BrokerClient> client);
  ~ClientSocketFactory() override;
  std::unique_ptr<net::DatagramClientSocket> CreateDatagramClientSocket(
      net::DatagramSocket::BindType bind_type,
      net::handles::NetworkHandle target_network,
      net::NetLog* net_log,
      const net::NetLogSource& source) override;
  std::unique_ptr<net::TransportClientSocket> CreateTransportClientSocket(
      const net::AddressList& addresses,
      net::handles::NetworkHandle target_network,
      std::unique_ptr<net::SocketPerformanceWatcher> socket_performance_watcher,
      net::NetworkQualityEstimator* network_quality_estimator,
      net::NetLog* net_log,
      const net::NetLogSource& source) override;
  std::unique_ptr<net::TransportClientSocket>
  CreateTransportClientSocketForDestination(
      const net::HostPortPair& destination,
      const net::NetworkAnonymizationKey& network_anonymization_key,
      const net::AddressList& addresses,
      net::handles::NetworkHandle target_network,
      std::unique_ptr<net::SocketPerformanceWatcher> socket_performance_watcher,
      net::NetworkQualityEstimator* network_quality_estimator,
      net::NetLog* net_log,
      const net::NetLogSource& source) override;
  std::unique_ptr<net::SSLClientSocket> CreateSSLClientSocket(
      net::SSLClientContext* context,
      std::unique_ptr<net::StreamSocket> stream_socket,
      const net::HostPortPair& host_and_port,
      const net::SSLConfig& ssl_config) override;

 private:
  scoped_refptr<BrokerClient> client_;
};

}  // namespace network::cm

#endif  // SERVICES_NETWORK_CM_CLIENT_SOCKET_FACTORY_H_
