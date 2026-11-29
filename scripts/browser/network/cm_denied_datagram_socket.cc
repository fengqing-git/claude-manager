// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "services/network/cm_denied_datagram_socket.h"

#include "base/types/expected.h"
#include "net/base/net_errors.h"
#include "net/log/net_log_source_type.h"

namespace network::cm {

DeniedDatagramSocket::DeniedDatagramSocket(net::NetLog* log)
    : net_log_(net::NetLogWithSource::Make(log,
                                         net::NetLogSourceType::SOCKET)) {}
DeniedDatagramSocket::~DeniedDatagramSocket() = default;
int DeniedDatagramSocket::Connect(const net::IPEndPoint&) {
  return net::ERR_NETWORK_ACCESS_DENIED;
}
int DeniedDatagramSocket::ConnectUsingNetwork(net::handles::NetworkHandle,
                                             const net::IPEndPoint&) {
  return net::ERR_NETWORK_ACCESS_DENIED;
}
int DeniedDatagramSocket::ConnectUsingDefaultNetwork(const net::IPEndPoint&) {
  return net::ERR_NETWORK_ACCESS_DENIED;
}
int DeniedDatagramSocket::ConnectAsync(const net::IPEndPoint&,
                                      net::CompletionOnceCallback) {
  return net::ERR_NETWORK_ACCESS_DENIED;
}
int DeniedDatagramSocket::ConnectUsingNetworkAsync(
    net::handles::NetworkHandle, const net::IPEndPoint&,
    net::CompletionOnceCallback) {
  return net::ERR_NETWORK_ACCESS_DENIED;
}
int DeniedDatagramSocket::ConnectUsingDefaultNetworkAsync(
    const net::IPEndPoint&, net::CompletionOnceCallback) {
  return net::ERR_NETWORK_ACCESS_DENIED;
}
net::handles::NetworkHandle DeniedDatagramSocket::GetBoundNetwork() const {
  return net::handles::kInvalidNetworkHandle;
}
void DeniedDatagramSocket::Close() {}
int DeniedDatagramSocket::GetPeerAddress(net::IPEndPoint*) const {
  return net::ERR_SOCKET_NOT_CONNECTED;
}
int DeniedDatagramSocket::GetLocalAddress(net::IPEndPoint*) const {
  return net::ERR_SOCKET_NOT_CONNECTED;
}
void DeniedDatagramSocket::UseNonBlockingIO() {}
int DeniedDatagramSocket::SetDoNotFragment() {
  return net::ERR_NETWORK_ACCESS_DENIED;
}
int DeniedDatagramSocket::SetRecvTos() {
  return net::ERR_NETWORK_ACCESS_DENIED;
}
int DeniedDatagramSocket::SetTos(net::DiffServCodePoint, net::EcnCodePoint) {
  return net::ERR_NETWORK_ACCESS_DENIED;
}
void DeniedDatagramSocket::SetMsgConfirm(bool) {}
const net::NetLogWithSource& DeniedDatagramSocket::NetLog() const {
  return net_log_;
}
net::DscpAndEcn DeniedDatagramSocket::GetLastTos() const { return {}; }
int DeniedDatagramSocket::Read(net::IOBuffer*, int,
                              net::CompletionOnceCallback) {
  return net::ERR_NETWORK_ACCESS_DENIED;
}
int DeniedDatagramSocket::Write(net::IOBuffer*, int, net::CompletionOnceCallback,
                               const net::NetworkTrafficAnnotationTag&) {
  return net::ERR_NETWORK_ACCESS_DENIED;
}
int DeniedDatagramSocket::SetReceiveBufferSize(int32_t) {
  return net::ERR_NETWORK_ACCESS_DENIED;
}
int DeniedDatagramSocket::SetSendBufferSize(int32_t) {
  return net::ERR_NETWORK_ACCESS_DENIED;
}
base::expected<net::DatagramsMetadata, net::Error>
DeniedDatagramSocket::ReadMultiple(
    net::IOBuffer*, size_t, size_t,
    base::OnceCallback<void(base::expected<net::DatagramsMetadata, net::Error>)>) {
  return base::unexpected(net::ERR_NETWORK_ACCESS_DENIED);
}
void DeniedDatagramSocket::ApplySocketTag(const net::SocketTag&) {}
int DeniedDatagramSocket::SetMulticastInterface(uint32_t) {
  return net::ERR_NETWORK_ACCESS_DENIED;
}

}  // namespace network::cm
