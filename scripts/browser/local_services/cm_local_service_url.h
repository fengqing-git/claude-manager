// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef NET_BASE_CM_LOCAL_SERVICE_URL_H_
#define NET_BASE_CM_LOCAL_SERVICE_URL_H_

#include "net/base/cm_local_service_policy.h"
#include "url/gurl.h"
#include "url/origin.h"

namespace net::cm_local_services {

inline Origin FromUrl(const GURL& url) {
  const int port = url.EffectiveIntPort();
  return Origin{
      std::string(url.scheme()), std::string(url.host()),
      port > 0 && port <= 65535 ? static_cast<uint16_t>(port) : uint16_t{0},
      !url.is_valid() || !url.IsStandard(),
      url.has_username() || url.has_password()};
}

inline Origin FromOrigin(const url::Origin& origin) {
  return Origin{std::string(origin.scheme()), std::string(origin.host()), origin.port(), origin.opaque(),
                false};
}

}  // namespace net::cm_local_services

#endif  // NET_BASE_CM_LOCAL_SERVICE_URL_H_
