// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef SERVICES_NETWORK_CM_LOCAL_SERVICE_REQUEST_H_
#define SERVICES_NETWORK_CM_LOCAL_SERVICE_REQUEST_H_

#include "base/memory/scoped_refptr.h"
#include "net/base/completion_once_callback.h"
#include "services/network/cm_broker_client.h"

class GURL;
namespace net {
class URLRequest;
}

namespace network::cm {

bool LocalServiceRequestAllowed(net::URLRequest& request,
                                bool background_worker);
int CheckLocalServiceRequest(net::URLRequest* request,
                             const GURL& effective_url,
                             bool background_worker,
                             scoped_refptr<BrokerClient> client,
                             net::CompletionOnceCallback callback);

}  // namespace network::cm

#endif  // SERVICES_NETWORK_CM_LOCAL_SERVICE_REQUEST_H_
