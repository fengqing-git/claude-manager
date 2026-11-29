// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "services/network/cm_broker_client.h"

#include <limits>
#include <utility>
#include <vector>

#include "base/functional/bind.h"
#include "base/memory/scoped_refptr.h"
#include "base/task/sequenced_task_runner.h"
#include "net/base/net_errors.h"

namespace network::cm {

scoped_refptr<BrokerClient> BrokerClient::Create(mojo::PlatformHandle endpoint) {
  return CreateWithChannel(CreatePlatformChannel(std::move(endpoint)));
}

scoped_refptr<BrokerClient> BrokerClient::CreateWithChannel(
    std::unique_ptr<BrokerChannel> channel) {
  auto client = base::WrapRefCounted(new BrokerClient(std::move(channel)));
  client->Start();
  return client;
}

BrokerClient::BrokerClient(std::unique_ptr<BrokerChannel> channel)
    : channel_(std::move(channel)) {}

BrokerClient::~BrokerClient() {
  DCHECK_CALLED_ON_VALID_SEQUENCE(sequence_checker_);
  if (channel_) {
    channel_->Close();
  }
}

void BrokerClient::Start() {
  DCHECK_CALLED_ON_VALID_SEQUENCE(sequence_checker_);
  connected_ = channel_ && channel_->Start(
                               base::BindRepeating(&BrokerClient::OnBytes,
                                                   weak_factory_.GetWeakPtr()),
                               base::BindRepeating(&BrokerClient::OnClosed,
                                                   weak_factory_.GetWeakPtr()));
  if (!connected_ && channel_) {
    channel_->Close();
  }
}

uint32_t BrokerClient::Request(base::DictValue request, ReplyCallback callback) {
  DCHECK_CALLED_ON_VALID_SEQUENCE(sequence_checker_);
  const auto spec = InspectRequest(request);
  if (!spec) {
    PostFailure(std::move(callback), net::ERR_INVALID_ARGUMENT);
    return 0;
  }
  if (!connected_) {
    PostFailure(std::move(callback), net::ERR_CONNECTION_CLOSED);
    return 0;
  }
  if (pending_.size() >= kMaxPending) {
    PostFailure(std::move(callback), net::ERR_INSUFFICIENT_RESOURCES);
    return 0;
  }
  if (next_request_ > std::numeric_limits<uint32_t>::max()) {
    Close(net::ERR_INSUFFICIENT_RESOURCES);
    PostFailure(std::move(callback), net::ERR_CONNECTION_CLOSED);
    return 0;
  }
  const auto id = static_cast<uint32_t>(next_request_++);
  request.Set("v", 1);
  SetUnsigned(request, "id", id);
  auto frame = EncodeFrame(request);
  if (!frame) {
    Close(net::ERR_INVALID_RESPONSE);
    PostFailure(std::move(callback), net::ERR_INVALID_ARGUMENT);
    return 0;
  }
  pending_.emplace(id, Pending{*spec, std::move(callback)});
  if (!channel_->Send(std::move(*frame))) {
    Close(net::ERR_CONNECTION_CLOSED);
  }
  return id;
}

void BrokerClient::Cancel(uint32_t request) {
  DCHECK_CALLED_ON_VALID_SEQUENCE(sequence_checker_);
  const auto found = pending_.find(request);
  if (found != pending_.end()) {
    found->second.callback.Reset();
  }
}

uint32_t BrokerClient::AcquireConnection() {
  DCHECK_CALLED_ON_VALID_SEQUENCE(sequence_checker_);
  if (!connected_ || connections_.size() >= kMaxConnections) {
    return 0;
  }
  if (next_connection_ > std::numeric_limits<uint32_t>::max()) {
    Close(net::ERR_INSUFFICIENT_RESOURCES);
    return 0;
  }
  const auto id = static_cast<uint32_t>(next_connection_++);
  connections_.insert(id);
  return id;
}

void BrokerClient::ReleaseConnection(uint32_t connection) {
  DCHECK_CALLED_ON_VALID_SEQUENCE(sequence_checker_);
  if (!connections_.contains(connection)) {
    return;
  }
  base::DictValue request;
  request.Set("op", "close");
  SetUnsigned(request, "connection", connection);
  if (!Request(std::move(request),
               base::BindOnce(&BrokerClient::OnReleased,
                              weak_factory_.GetWeakPtr(), connection))) {
    Close(net::ERR_CONNECTION_CLOSED);
  }
}

void BrokerClient::OnReleased(uint32_t connection,
                              int error,
                              base::DictValue reply) {
  DCHECK_CALLED_ON_VALID_SEQUENCE(sequence_checker_);
  connections_.erase(connection);
}

void BrokerClient::OnBytes(std::string bytes) {
  DCHECK_CALLED_ON_VALID_SEQUENCE(sequence_checker_);
  scoped_refptr<BrokerClient> keep_alive(this);
  if (!connected_) {
    return;
  }
  std::vector<base::DictValue> replies;
  if (!decoder_.Push(bytes, &replies)) {
    Close(net::ERR_INVALID_RESPONSE);
    return;
  }
  for (auto& reply : replies) {
    const auto id = ReadUnsigned(reply.Find("id"));
    if (!id) {
      Close(net::ERR_INVALID_RESPONSE);
      return;
    }
    const auto found = pending_.find(*id);
    int error = net::ERR_INVALID_RESPONSE;
    if (found == pending_.end() ||
        !ValidateReply(reply, found->second.spec, &error)) {
      Close(net::ERR_INVALID_RESPONSE);
      return;
    }
    auto callback = std::move(found->second.callback);
    pending_.erase(found);
    if (callback) {
      std::move(callback).Run(error, std::move(reply));
    }
    if (!connected_) {
      return;
    }
  }
}

void BrokerClient::Close(int error) {
  DCHECK_CALLED_ON_VALID_SEQUENCE(sequence_checker_);
  connected_ = false;
  error = error < 0 ? error : net::ERR_CONNECTION_CLOSED;
  if (channel_) {
    channel_->Close();
  }
  connections_.clear();
  decoder_ = FrameDecoder();
  auto pending = std::move(pending_);
  pending_.clear();
  for (auto& [id, request] : pending) {
    if (request.callback) {
      PostFailure(std::move(request.callback), error);
    }
  }
}

void BrokerClient::OnClosed() {
  Close(net::ERR_CONNECTION_CLOSED);
}

bool BrokerClient::is_connected() const {
  DCHECK_CALLED_ON_VALID_SEQUENCE(sequence_checker_);
  return connected_;
}

void BrokerClient::PostFailure(ReplyCallback callback, int error) {
  if (!callback) {
    return;
  }
  base::SequencedTaskRunner::GetCurrentDefault()->PostTask(
      FROM_HERE, base::BindOnce(std::move(callback), error, base::DictValue()));
}

}  // namespace network::cm
