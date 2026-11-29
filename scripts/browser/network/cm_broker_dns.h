// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef SERVICES_NETWORK_CM_BROKER_DNS_H_
#define SERVICES_NETWORK_CM_BROKER_DNS_H_

#include "services/network/cm_broker_client.h"

namespace network::cm {

COMPONENT_EXPORT(NETWORK_SERVICE) void InstallDnsOverride(
    scoped_refptr<BrokerClient> client);

}  // namespace network::cm

#endif  // SERVICES_NETWORK_CM_BROKER_DNS_H_
