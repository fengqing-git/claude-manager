// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "services/network/cm_broker_dns.h"

#include <optional>
#include <string>
#include <utility>

#include "base/functional/bind.h"
#include "base/task/sequenced_task_runner.h"
#include "net/base/address_list.h"
#include "net/base/cm_local_service_policy.h"
#include "net/base/ip_address.h"
#include "net/base/net_errors.h"
#include "net/dns/host_resolver_system_task.h"

namespace network::cm {
namespace {

void Resolved(net::SystemDnsResultsCallback callback,
              int error,
              base::DictValue reply) {
  net::IPAddressList addresses;
  if (error == net::OK) {
    for (const auto& value : *reply.FindList("addresses")) {
      net::IPAddress address;
      if (!address.AssignFromIPLiteral(value.GetString()) ||
          !address.IsIPv4()) {
        error = net::ERR_INVALID_RESPONSE;
        addresses.clear();
        break;
      }
      addresses.push_back(address);
    }
    if (addresses.empty() && error == net::OK) {
      error = net::ERR_NAME_NOT_RESOLVED;
    }
  }
  std::move(callback).Run(
      net::AddressList::CreateFromIPAddressList(addresses, {}), 0, error);
}

void Resolve(scoped_refptr<BrokerClient> client,
             const std::optional<std::string>& host,
             net::AddressFamily family,
             net::HostResolverFlags flags,
             net::SystemDnsResultsCallback callback,
             net::handles::NetworkHandle network) {
  if (!host || family == net::ADDRESS_FAMILY_IPV6 ||
      network != net::handles::kInvalidNetworkHandle) {
    base::SequencedTaskRunner::GetCurrentDefault()->PostTask(
        FROM_HERE, base::BindOnce(std::move(callback), net::AddressList(), 0,
                                  net::ERR_NAME_NOT_RESOLVED));
    return;
  }
  const auto kind = net::cm_local_services::ClassifyHost(*host);
  if (kind != net::cm_local_services::HostKind::kExternal) {
    const bool allowed = kind == net::cm_local_services::HostKind::kGuest ||
                         kind == net::cm_local_services::HostKind::kHost;
    base::SequencedTaskRunner::GetCurrentDefault()->PostTask(
        FROM_HERE,
        base::BindOnce(std::move(callback),
                       allowed ? net::AddressList::CreateFromIPAddressList(
                                     {net::IPAddress::IPv4Localhost()}, {})
                               : net::AddressList(),
                       0, allowed ? net::OK : net::ERR_NAME_NOT_RESOLVED));
    return;
  }
  base::DictValue request;
  request.Set("op", "resolve");
  request.Set("host", *host);
  client->Request(std::move(request),
                  base::BindOnce(&Resolved, std::move(callback)));
}

}  // namespace

void InstallDnsOverride(scoped_refptr<BrokerClient> client) {
  net::SetSystemDnsResolverOverride(
      base::BindRepeating(&Resolve, std::move(client)));
}

}  // namespace network::cm
