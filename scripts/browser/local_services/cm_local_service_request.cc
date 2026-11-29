// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "services/network/cm_local_service_request.h"

#include <memory>
#include <utility>

#include "base/functional/bind.h"
#include "base/memory/weak_ptr.h"
#include "base/supports_user_data.h"
#include "base/timer/timer.h"
#include "net/base/cm_local_service_url.h"
#include "net/base/isolation_info.h"
#include "net/base/net_errors.h"
#include "net/url_request/url_request.h"

namespace network::cm {
namespace {

namespace local = net::cm_local_services;
constexpr int kPendingKey = 0;

base::DictValue EndpointValue(local::Endpoint endpoint) {
  return base::DictValue()
      .Set("target",
           endpoint.target == local::Target::kGuest ? "guest" : "host")
      .Set("port", static_cast<int>(endpoint.port));
}

local::RequestContext ContextFor(net::URLRequest& request,
                                 const GURL& url,
                                 bool background_worker) {
  local::RequestContext context;
  context.destination = local::FromUrl(url);
  if (request.initiator()) {
    context.initiator = local::FromOrigin(*request.initiator());
  }
  if (request.isolation_info().top_frame_origin()) {
    context.top_frame =
        local::FromOrigin(*request.isolation_info().top_frame_origin());
  }
  if (request.isolation_info().request_type() ==
      net::IsolationInfo::RequestType::kMainFrame) {
    context.kind = local::ContextKind::kNavigation;
    context.trusted_navigation = request.cm_local_browser_navigation();
  } else if (background_worker) {
    context.kind = local::ContextKind::kBackgroundWorker;
  }
  for (const auto& hop : request.url_chain()) {
    context.redirect_chain.push_back(local::FromUrl(hop));
  }
  return context;
}

std::optional<base::DictValue> CheckPayload(
    const local::RequestContext& context) {
  const auto destination = local::LocalEndpoint(context.destination);
  if (!destination) {
    return std::nullopt;
  }
  base::DictValue source;
  if (context.kind == local::ContextKind::kNavigation &&
      context.trusted_navigation) {
    source.Set("kind", "browser_navigation");
  } else {
    const auto initiator = context.initiator
                               ? local::LocalEndpoint(*context.initiator)
                               : std::nullopt;
    if (!initiator) {
      return std::nullopt;
    }
    source.Set("initiator", EndpointValue(*initiator));
    if (context.kind == local::ContextKind::kBackgroundWorker &&
        !context.top_frame) {
      source.Set("kind", "background_worker");
    } else {
      const auto top_frame = context.top_frame
                                 ? local::LocalEndpoint(*context.top_frame)
                                 : std::nullopt;
      if (!top_frame) {
        return std::nullopt;
      }
      source.Set("kind", "local");
      source.Set("top_frame", EndpointValue(*top_frame));
    }
  }
  return base::DictValue()
      .Set("op", "local_check")
      .Set("destination", EndpointValue(*destination))
      .Set("source", std::move(source));
}

class PendingCheck : public base::SupportsUserData::Data {
 public:
  PendingCheck(scoped_refptr<BrokerClient> client,
               base::WeakPtr<net::URLRequest> request,
               local::RequestContext context,
               uint32_t revision,
               net::CompletionOnceCallback callback)
      : client_(std::move(client)),
        request_(std::move(request)),
        context_(std::move(context)),
        revision_(revision),
        callback_(std::move(callback)) {}

  ~PendingCheck() override { client_->Cancel(id_); }

  void Start(base::DictValue payload) {
    timer_.Start(
        FROM_HERE, base::Seconds(5),
        base::BindOnce(&PendingCheck::TimedOut, weak_factory_.GetWeakPtr()));
    id_ = client_->Request(
        std::move(payload),
        base::BindOnce(&PendingCheck::Replied, weak_factory_.GetWeakPtr()));
  }

 private:
  void TimedOut() {
    client_->Cancel(id_);
    Finish(net::ERR_TIMED_OUT);
  }

  void Replied(int error, base::DictValue) {
    id_ = 0;
    Finish(error);
  }

  void Finish(int error) {
    timer_.Stop();
    if (!request_ || !callback_) {
      return;
    }
    if (error == net::OK &&
        (local::CurrentPolicy().Evaluate(context_) != local::Decision::kAllow ||
         !local::CurrentPolicy().CanCompleteOperation(revision_))) {
      error = net::ERR_NETWORK_ACCESS_DENIED;
    }
    std::move(callback_).Run(error);
  }

  const scoped_refptr<BrokerClient> client_;
  const base::WeakPtr<net::URLRequest> request_;
  const local::RequestContext context_;
  const uint32_t revision_;
  net::CompletionOnceCallback callback_;
  uint32_t id_ = 0;
  base::OneShotTimer timer_;
  base::WeakPtrFactory<PendingCheck> weak_factory_{this};
};

}  // namespace

bool LocalServiceRequestAllowed(net::URLRequest& request,
                                bool background_worker) {
  return local::CurrentPolicy().Evaluate(
             ContextFor(request, request.url(), background_worker)) !=
         local::Decision::kBlock;
}

int CheckLocalServiceRequest(net::URLRequest* request,
                             const GURL& effective_url,
                             bool background_worker,
                             scoped_refptr<BrokerClient> client,
                             net::CompletionOnceCallback callback) {
  const auto context = ContextFor(*request, effective_url, background_worker);
  const uint32_t revision = local::CurrentPolicy().CaptureOperationRevision(
      context.destination);
  const auto decision = local::CurrentPolicy().Evaluate(context);
  if (decision == local::Decision::kNotLocal) {
    return net::OK;
  }
  if (decision != local::Decision::kAllow || !client ||
      !client->is_connected() ||
      !local::CurrentPolicy().CanCompleteOperation(revision)) {
    return net::ERR_NETWORK_ACCESS_DENIED;
  }
  auto payload = CheckPayload(context);
  if (!payload) {
    return net::ERR_NETWORK_ACCESS_DENIED;
  }
  auto pending = std::make_unique<PendingCheck>(
      std::move(client), request->GetWeakPtr(), context, revision, std::move(callback));
  auto* raw = pending.get();
  request->SetUserData(&kPendingKey, std::move(pending));
  raw->Start(std::move(*payload));
  return net::ERR_IO_PENDING;
}

}  // namespace network::cm
