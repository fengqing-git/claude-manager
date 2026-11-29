// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "services/network/cm_transport_client_socket.h"

#include <algorithm>
#include <utility>

#include "base/base64.h"
#include "base/check.h"
#include "base/containers/span.h"
#include "base/functional/bind.h"
#include "base/task/sequenced_task_runner.h"
#include "net/base/net_errors.h"
#include "net/log/net_log_source_type.h"

namespace network::cm {

TransportClientSocket::TransportClientSocket(
    scoped_refptr<BrokerClient> client,
    const net::AddressList& addresses,
    net::NetLog* net_log,
    bool is_allowed,
    std::optional<net::cm_local_services::Endpoint> local_endpoint)
    : client_(std::move(client)),
      addresses_(addresses),
      net_log_(
          net::NetLogWithSource::Make(net_log, net::NetLogSourceType::SOCKET)),
      is_allowed_(is_allowed),
      local_endpoint_(local_endpoint),
      local_revision_(
          local_endpoint
              ? net::cm_local_services::CurrentPolicy().Read().revision
              : 0) {}

TransportClientSocket::~TransportClientSocket() {
  Disconnect();
}

int TransportClientSocket::Bind(const net::IPEndPoint& address) {
  return net::ERR_NETWORK_ACCESS_DENIED;
}

void TransportClientSocket::SetBeforeConnectCallback(
    const BeforeConnectCallback& callback) {
  before_connect_ = callback;
}

int TransportClientSocket::Connect(net::CompletionOnceCallback callback) {
  if (!is_allowed_) {
    return net::ERR_NETWORK_ACCESS_DENIED;
  }
  if (local_endpoint_ &&
      (local_revision_ == 0 ||
       local_revision_ !=
           net::cm_local_services::CurrentPolicy().Read().revision ||
       !net::cm_local_services::CurrentPolicy().Allows(*local_endpoint_))) {
    return net::ERR_NETWORK_ACCESS_DENIED;
  }
  if (IsConnected()) {
    return net::OK;
  }
  if (connect_callback_) {
    return net::ERR_UNEXPECTED;
  }
  if (connection_) {
    Disconnect();
  }
  if (!client_->is_connected()) {
    return net::ERR_CONNECTION_CLOSED;
  }
  if (addresses_.empty()) {
    return net::ERR_ADDRESS_INVALID;
  }
  for (const auto& endpoint : addresses_) {
    if (endpoint.port() == 0 ||
        (!local_endpoint_ && !endpoint.address().IsIPv4()) ||
        (local_endpoint_ && (!endpoint.address().IsLoopback() ||
                             endpoint.port() != local_endpoint_->port))) {
      return net::ERR_NETWORK_ACCESS_DENIED;
    }
  }
  if (before_connect_) {
    const int error = before_connect_.Run();
    if (error != net::OK) {
      return error == net::ERR_IO_PENDING ? net::ERR_UNEXPECTED : error;
    }
  }
  connect_callback_ = std::move(callback);
  next_address_ = 0;
  AcquireAndConnect(/*run_before_connect=*/false);
  return net::ERR_IO_PENDING;
}

void TransportClientSocket::AcquireAndConnect(bool run_before_connect) {
  connection_ = client_->AcquireConnection();
  if (!connection_) {
    auto runner = base::SequencedTaskRunner::GetCurrentDefault();
    if (client_->is_connected()) {
      // Every broker connection is in use; retry until one is released or
      // Chromium gives up on the connect job.
      runner->PostDelayedTask(
          FROM_HERE,
          base::BindOnce(&TransportClientSocket::AcquireAndConnect,
                         weak_factory_.GetWeakPtr(), run_before_connect),
          kConnectionRetryDelay);
    } else {
      runner->PostTask(FROM_HERE,
                       base::BindOnce(&TransportClientSocket::FinishConnect,
                                      weak_factory_.GetWeakPtr(),
                                      net::ERR_CONNECTION_CLOSED));
    }
    return;
  }
  if (run_before_connect && before_connect_) {
    const int error = before_connect_.Run();
    if (error != net::OK) {
      FinishConnect(error == net::ERR_IO_PENDING ? net::ERR_UNEXPECTED : error);
      return;
    }
  }
  BeginConnect();
}

void TransportClientSocket::BeginConnect() {
  peer_ = addresses_[next_address_++];
  base::DictValue request;
  SetUnsigned(request, "connection", connection_);
  if (local_endpoint_) {
    request.Set("op", "local_connect");
    request.Set("policy_revision", static_cast<int>(local_revision_));
    request.Set("target", local_endpoint_->target ==
                                  net::cm_local_services::Target::kGuest
                              ? "guest"
                              : "host");
    request.Set("port", static_cast<int>(local_endpoint_->port));
  } else {
    request.Set("op", "connect");
    request.Set("ip", peer_.address().ToString());
    request.Set("port", static_cast<int>(peer_.port()));
  }
  connect_request_ = client_->Request(
      std::move(request), base::BindOnce(&TransportClientSocket::OnConnect,
                                         weak_factory_.GetWeakPtr()));
}

void TransportClientSocket::OnConnect(int error, base::DictValue reply) {
  connect_request_ = 0;
  if (error != net::OK && client_->is_connected() &&
      next_address_ < addresses_.size()) {
    client_->ReleaseConnection(connection_);
    connection_ = 0;
    AcquireAndConnect(/*run_before_connect=*/true);
    return;
  }
  FinishConnect(error);
}

void TransportClientSocket::FinishConnect(int error) {
  connected_ = error == net::OK;
  if (connected_) {
    ReadAhead();
  } else {
    client_->ReleaseConnection(connection_);
    connection_ = 0;
  }
  auto callback = std::move(connect_callback_);
  if (callback) {
    std::move(callback).Run(error);
  }
}

void TransportClientSocket::Disconnect() {
  weak_factory_.InvalidateWeakPtrs();
  client_->Cancel(connect_request_);
  client_->Cancel(read_request_);
  client_->Cancel(write_request_);
  client_->ReleaseConnection(connection_);
  connection_ = connect_request_ = read_request_ = write_request_ = 0;
  connect_callback_.Reset();
  read_callback_.Reset();
  write_callback_.Reset();
  read_buffer_.reset();
  read_length_ = 0;
  write_buffer_.reset();
  buffered_.clear();
  connected_ = false;
  reading_ = false;
  used_ = false;
  eof_ = false;
  received_ = 0;
}

bool TransportClientSocket::IsConnected() const {
  return connected_ && !eof_ && client_->is_connected();
}

bool TransportClientSocket::IsConnectedAndIdle() const {
  return IsConnected() && !read_callback_ && !write_callback_ &&
         buffered_.empty();
}

int TransportClientSocket::GetPeerAddress(net::IPEndPoint* address) const {
  if (!IsConnected()) {
    return net::ERR_SOCKET_NOT_CONNECTED;
  }
  *address = peer_;
  return net::OK;
}

int TransportClientSocket::GetLocalAddress(net::IPEndPoint* address) const {
  if (!IsConnected()) {
    return net::ERR_SOCKET_NOT_CONNECTED;
  }
  net::IPAddress logical_address;
  CHECK(logical_address.AssignFromIPLiteral("0.0.0.0"));
  *address = net::IPEndPoint(logical_address, 0);
  return net::OK;
}

const net::NetLogWithSource& TransportClientSocket::NetLog() const {
  return net_log_;
}

bool TransportClientSocket::WasEverUsed() const {
  return used_;
}

net::NextProto TransportClientSocket::GetNegotiatedProtocol() const {
  return net::NextProto::kProtoUnknown;
}

bool TransportClientSocket::GetSSLInfo(net::SSLInfo* info) {
  return false;
}

int64_t TransportClientSocket::GetTotalReceivedBytes() const {
  return received_;
}

void TransportClientSocket::ApplySocketTag(const net::SocketTag& tag) {}

int TransportClientSocket::Read(net::IOBuffer* buffer,
                                int length,
                                net::CompletionOnceCallback callback) {
  if (length <= 0 || !buffer || read_callback_) {
    return net::ERR_INVALID_ARGUMENT;
  }
  if (!buffered_.empty()) {
    used_ = true;
    return TakeBuffered(buffer, length);
  }
  if (eof_) {
    return 0;
  }
  if (!IsConnected()) {
    return net::ERR_SOCKET_NOT_CONNECTED;
  }
  read_buffer_ = buffer;
  read_length_ = length;
  read_callback_ = std::move(callback);
  used_ = true;
  ReadAhead();
  return net::ERR_IO_PENDING;
}

void TransportClientSocket::ReadAhead() {
  if (!connected_ || eof_ || reading_ || !buffered_.empty() ||
      !client_->is_connected()) {
    return;
  }
  reading_ = true;
  base::DictValue request;
  request.Set("op", "read");
  SetUnsigned(request, "connection", connection_);
  request.Set("limit", receive_limit_);
  read_request_ = client_->Request(
      std::move(request), base::BindOnce(&TransportClientSocket::OnRead,
                                         weak_factory_.GetWeakPtr()));
}

void TransportClientSocket::OnRead(int error, base::DictValue reply) {
  read_request_ = 0;
  reading_ = false;
  std::string data;
  if (error == net::OK) {
    CHECK(base::Base64Decode(*reply.FindString("data"), &data));
    received_ += static_cast<int64_t>(data.size());
    eof_ = data.empty();
  } else {
    connected_ = false;
  }
  buffered_ = std::move(data);
  if (!read_callback_) {
    return;
  }
  int result = error;
  if (error == net::OK) {
    result = eof_ ? 0 : TakeBuffered(read_buffer_.get(), read_length_);
  }
  read_buffer_.reset();
  read_length_ = 0;
  auto callback = std::move(read_callback_);
  std::move(callback).Run(result);
}

int TransportClientSocket::TakeBuffered(net::IOBuffer* buffer, int length) {
  const size_t count = std::min(buffered_.size(), static_cast<size_t>(length));
  buffer->span().first(count).copy_from(
      base::as_byte_span(buffered_).first(count));
  buffered_.erase(0, count);
  ReadAhead();
  return static_cast<int>(count);
}

int TransportClientSocket::Write(
    net::IOBuffer* buffer,
    int length,
    net::CompletionOnceCallback callback,
    const net::NetworkTrafficAnnotationTag& annotation) {
  if (!IsConnected()) {
    return net::ERR_SOCKET_NOT_CONNECTED;
  }
  if (length <= 0 || !buffer || write_callback_) {
    return net::ERR_INVALID_ARGUMENT;
  }
  write_buffer_ = buffer;
  write_callback_ = std::move(callback);
  used_ = true;
  base::DictValue request;
  request.Set("op", "write");
  SetUnsigned(request, "connection", connection_);
  request.Set("data", base::Base64Encode(buffer->span().first(
                          static_cast<size_t>(std::min(length, send_limit_)))));
  write_request_ = client_->Request(
      std::move(request), base::BindOnce(&TransportClientSocket::OnWrite,
                                         weak_factory_.GetWeakPtr()));
  return net::ERR_IO_PENDING;
}

void TransportClientSocket::OnWrite(int error, base::DictValue reply) {
  write_request_ = 0;
  if (error != net::OK) {
    connected_ = false;
  }
  const int result = error == net::OK
                         ? static_cast<int>(*ReadUnsigned(reply.Find("count")))
                         : error;
  write_buffer_.reset();
  auto callback = std::move(write_callback_);
  if (callback) {
    std::move(callback).Run(result);
  }
}

int TransportClientSocket::SetReceiveBufferSize(int32_t size) {
  if (size <= 0) {
    return net::ERR_INVALID_ARGUMENT;
  }
  receive_limit_ = std::min(size, static_cast<int>(kMaxData));
  return net::OK;
}

int TransportClientSocket::SetSendBufferSize(int32_t size) {
  if (size <= 0) {
    return net::ERR_INVALID_ARGUMENT;
  }
  send_limit_ = std::min(size, static_cast<int>(kMaxData));
  return net::OK;
}

}  // namespace network::cm
