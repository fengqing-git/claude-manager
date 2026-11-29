// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef SERVICES_NETWORK_CM_BROKER_CHANNEL_H_
#define SERVICES_NETWORK_CM_BROKER_CHANNEL_H_

#include <memory>
#include <string>

#include "base/functional/callback.h"
#include "base/component_export.h"
#include "mojo/public/cpp/platform/platform_handle.h"

namespace network::cm {

class COMPONENT_EXPORT(NETWORK_SERVICE) BrokerChannel {
 public:
  using DataCallback = base::RepeatingCallback<void(std::string)>;
  using ErrorCallback = base::RepeatingClosure;

  virtual ~BrokerChannel() = default;
  virtual bool Start(DataCallback data, ErrorCallback error) = 0;
  virtual bool Send(std::string frame) = 0;
  virtual void Close() = 0;
};

COMPONENT_EXPORT(NETWORK_SERVICE) std::unique_ptr<BrokerChannel>
CreatePlatformChannel(mojo::PlatformHandle handle);

}  // namespace network::cm

#endif  // SERVICES_NETWORK_CM_BROKER_CHANNEL_H_
