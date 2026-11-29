// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef SERVICES_NETWORK_CM_BROKER_CLIENT_H_
#define SERVICES_NETWORK_CM_BROKER_CLIENT_H_

#include <cstdint>
#include <map>
#include <memory>
#include <set>

#include "base/functional/callback.h"
#include "base/memory/ref_counted.h"
#include "base/memory/weak_ptr.h"
#include "base/sequence_checker.h"
#include "base/values.h"
#include "services/network/cm_broker_channel.h"
#include "services/network/cm_broker_protocol.h"

namespace network::cm {

class COMPONENT_EXPORT(NETWORK_SERVICE) BrokerClient final
    : public base::RefCounted<BrokerClient> {
 public:
  using ReplyCallback = base::OnceCallback<void(int, base::DictValue)>;

  static scoped_refptr<BrokerClient> Create(mojo::PlatformHandle endpoint);
  static scoped_refptr<BrokerClient> CreateWithChannel(
      std::unique_ptr<BrokerChannel> channel);

  uint32_t Request(base::DictValue request, ReplyCallback callback);
  void Cancel(uint32_t request);
  uint32_t AcquireConnection();
  void ReleaseConnection(uint32_t connection);
  void Close(int error);
  bool is_connected() const;

 private:
  friend class base::RefCounted<BrokerClient>;
  friend class BrokerClientTest;

  struct Pending {
    ReplySpec spec;
    ReplyCallback callback;
  };

  explicit BrokerClient(std::unique_ptr<BrokerChannel> channel);
  ~BrokerClient();
  void Start();
  void OnBytes(std::string bytes);
  void OnClosed();
  void OnReleased(uint32_t connection, int error, base::DictValue reply);
  void PostFailure(ReplyCallback callback, int error);

  std::unique_ptr<BrokerChannel> channel_;
  FrameDecoder decoder_;
  std::map<uint32_t, Pending> pending_;
  std::set<uint32_t> connections_;
  uint64_t next_request_ = 1;
  uint64_t next_connection_ = 1;
  bool connected_ = false;
  SEQUENCE_CHECKER(sequence_checker_);
  base::WeakPtrFactory<BrokerClient> weak_factory_{this};
};

}  // namespace network::cm

#endif  // SERVICES_NETWORK_CM_BROKER_CLIENT_H_
