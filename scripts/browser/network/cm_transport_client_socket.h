// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef SERVICES_NETWORK_CM_TRANSPORT_CLIENT_SOCKET_H_
#define SERVICES_NETWORK_CM_TRANSPORT_CLIENT_SOCKET_H_

#include <cstdint>
#include <optional>
#include <string>

#include "base/memory/scoped_refptr.h"
#include "base/memory/weak_ptr.h"
#include "base/time/time.h"
#include "net/base/address_list.h"
#include "net/base/cm_local_service_policy.h"
#include "net/base/io_buffer.h"
#include "net/log/net_log_with_source.h"
#include "net/socket/transport_client_socket.h"
#include "services/network/cm_broker_client.h"

namespace network::cm {

inline constexpr base::TimeDelta kConnectionRetryDelay = base::Milliseconds(50);

class COMPONENT_EXPORT(NETWORK_SERVICE) TransportClientSocket final
    : public net::TransportClientSocket {
 public:
  TransportClientSocket(scoped_refptr<BrokerClient> client,
                        const net::AddressList& addresses,
                        net::NetLog* net_log,
                        bool is_allowed = true,
                        std::optional<net::cm_local_services::Endpoint>
                            local_endpoint = std::nullopt);
  ~TransportClientSocket() override;

  int Bind(const net::IPEndPoint& address) override;
  void SetBeforeConnectCallback(const BeforeConnectCallback& callback) override;
  int Connect(net::CompletionOnceCallback callback) override;
  void Disconnect() override;
  bool IsConnected() const override;
  bool IsConnectedAndIdle() const override;
  int GetPeerAddress(net::IPEndPoint* address) const override;
  int GetLocalAddress(net::IPEndPoint* address) const override;
  const net::NetLogWithSource& NetLog() const override;
  bool WasEverUsed() const override;
  net::NextProto GetNegotiatedProtocol() const override;
  bool GetSSLInfo(net::SSLInfo* info) override;
  int64_t GetTotalReceivedBytes() const override;
  void ApplySocketTag(const net::SocketTag& tag) override;
  int Read(net::IOBuffer* buffer,
           int length,
           net::CompletionOnceCallback callback) override;
  int Write(net::IOBuffer* buffer,
            int length,
            net::CompletionOnceCallback callback,
            const net::NetworkTrafficAnnotationTag& annotation) override;
  int SetReceiveBufferSize(int32_t size) override;
  int SetSendBufferSize(int32_t size) override;

 private:
  // Takes a broker connection, retrying while all are in use, then connects
  // to the next address.
  void AcquireAndConnect(bool run_before_connect);
  void BeginConnect();
  void OnConnect(int error, base::DictValue reply);
  void FinishConnect(int error);
  // Keeps one broker read outstanding while connected, so an idle socket
  // learns that the peer closed or sent data, as a kernel socket would.
  void ReadAhead();
  void OnRead(int error, base::DictValue reply);
  int TakeBuffered(net::IOBuffer* buffer, int length);
  void OnWrite(int error, base::DictValue reply);

  scoped_refptr<BrokerClient> client_;
  const net::AddressList addresses_;
  net::NetLogWithSource net_log_;
  const bool is_allowed_;
  const std::optional<net::cm_local_services::Endpoint> local_endpoint_;
  const uint32_t local_revision_;
  BeforeConnectCallback before_connect_;
  net::CompletionOnceCallback connect_callback_;
  net::CompletionOnceCallback read_callback_;
  net::CompletionOnceCallback write_callback_;
  scoped_refptr<net::IOBuffer> read_buffer_;
  int read_length_ = 0;
  scoped_refptr<net::IOBuffer> write_buffer_;
  std::string buffered_;
  uint32_t connection_ = 0;
  uint32_t connect_request_ = 0;
  uint32_t read_request_ = 0;
  uint32_t write_request_ = 0;
  size_t next_address_ = 0;
  net::IPEndPoint peer_;
  int64_t received_ = 0;
  int receive_limit_ = kMaxData;
  int send_limit_ = kMaxData;
  bool connected_ = false;
  bool reading_ = false;
  bool used_ = false;
  bool eof_ = false;
  base::WeakPtrFactory<TransportClientSocket> weak_factory_{this};
};

}  // namespace network::cm

#endif  // SERVICES_NETWORK_CM_TRANSPORT_CLIENT_SOCKET_H_
