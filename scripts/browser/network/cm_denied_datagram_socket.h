// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef SERVICES_NETWORK_CM_DENIED_DATAGRAM_SOCKET_H_
#define SERVICES_NETWORK_CM_DENIED_DATAGRAM_SOCKET_H_

#include "net/log/net_log_with_source.h"
#include "base/component_export.h"
#include "net/socket/datagram_client_socket.h"

namespace network::cm {

class COMPONENT_EXPORT(NETWORK_SERVICE) DeniedDatagramSocket final
    : public net::DatagramClientSocket {
 public:
  explicit DeniedDatagramSocket(net::NetLog* net_log);
  ~DeniedDatagramSocket() override;
  int Connect(const net::IPEndPoint& address) override;
  int ConnectUsingNetwork(net::handles::NetworkHandle network,
                          const net::IPEndPoint& address) override;
  int ConnectUsingDefaultNetwork(const net::IPEndPoint& address) override;
  int ConnectAsync(const net::IPEndPoint& address,
                   net::CompletionOnceCallback callback) override;
  int ConnectUsingNetworkAsync(net::handles::NetworkHandle network,
                               const net::IPEndPoint& address,
                               net::CompletionOnceCallback callback) override;
  int ConnectUsingDefaultNetworkAsync(
      const net::IPEndPoint& address,
      net::CompletionOnceCallback callback) override;
  net::handles::NetworkHandle GetBoundNetwork() const override;
  void Close() override;
  int GetPeerAddress(net::IPEndPoint* address) const override;
  int GetLocalAddress(net::IPEndPoint* address) const override;
  void UseNonBlockingIO() override;
  int SetDoNotFragment() override;
  int SetRecvTos() override;
  int SetTos(net::DiffServCodePoint dscp, net::EcnCodePoint ecn) override;
  void SetMsgConfirm(bool confirm) override;
  const net::NetLogWithSource& NetLog() const override;
  net::DscpAndEcn GetLastTos() const override;
  int Read(net::IOBuffer* buffer, int length,
           net::CompletionOnceCallback callback) override;
  int Write(net::IOBuffer* buffer, int length,
            net::CompletionOnceCallback callback,
            const net::NetworkTrafficAnnotationTag& annotation) override;
  int SetReceiveBufferSize(int32_t size) override;
  int SetSendBufferSize(int32_t size) override;
  base::expected<net::DatagramsMetadata, net::Error> ReadMultiple(
      net::IOBuffer* buffer, size_t length, size_t max_message_size,
      base::OnceCallback<void(base::expected<net::DatagramsMetadata, net::Error>)>
          callback) override;
  void ApplySocketTag(const net::SocketTag& tag) override;
  int SetMulticastInterface(uint32_t interface_index) override;

 private:
  net::NetLogWithSource net_log_;
};

}  // namespace network::cm

#endif  // SERVICES_NETWORK_CM_DENIED_DATAGRAM_SOCKET_H_
