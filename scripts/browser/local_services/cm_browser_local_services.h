// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef CHROME_BROWSER_CM_BROWSER_LOCAL_SERVICES_H_
#define CHROME_BROWSER_CM_BROWSER_LOCAL_SERVICES_H_

#include "base/functional/callback_forward.h"
#include "net/base/cm_local_service_policy.h"
#include "services/network/public/mojom/network_service.mojom-forward.h"

class Profile;

namespace cm_browser {

network::mojom::CmLocalServicesPolicyPtr LocalServicesMojoSnapshot();
void ApplyLocalServicesPolicy(Profile* profile,
                              net::cm_local_services::Snapshot snapshot,
                              base::OnceCallback<void(bool)> applied);

}  // namespace cm_browser

#endif  // CHROME_BROWSER_CM_BROWSER_LOCAL_SERVICES_H_
