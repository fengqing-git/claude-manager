"""Revoke pending requests and active sockets before acknowledging a snapshot."""

PATHS = (
    "services/network/network_service.h",
    "services/network/network_service.cc",
    "services/network/network_context.h",
    "services/network/network_context.cc",
    "services/network/websocket_factory.h",
    "services/network/websocket_factory.cc",
    "services/network/websocket.h",
    "services/network/websocket.cc",
    "services/network/url_loader.h",
    "services/network/url_loader.cc",
)


def apply(path, source, once):
    if path.endswith("/network_service.h"):
        return once(source, "  // mojom::NetworkService implementation:\n",
                    "  // mojom::NetworkService implementation:\n"
                    "  void SetCmLocalServicesPolicy(\n"
                    "      mojom::CmLocalServicesPolicyPtr policy,\n"
                    "      SetCmLocalServicesPolicyCallback applied) override;\n")
    if path.endswith("/network_service.cc"):
        source = once(source, '#include "services/network/network_service.h"',
                      '#include "services/network/network_service.h"\n'
                      '#include "net/base/cm_local_service_policy.h"')
        source = once(source, "  if (cm_browser_managed_) {\n"
                      "    CHECK(params->cm_browser_endpoint.is_valid());",
                      "  if (cm_browser_managed_) {\n"
                      "    auto& local = net::cm_local_services::CurrentPolicy();\n"
                      "    local.RequireConfiguration();\n"
                      "    CHECK(params->cm_local_services);\n"
                      "    CHECK(local.Apply({params->cm_local_services->revision,\n"
                      "                       params->cm_local_services->guest_ports,\n"
                      "                       params->cm_local_services->host_ports}));\n"
                      "    CHECK(params->cm_browser_endpoint.is_valid());")
        return once(source, "void NetworkService::SetParams(mojom::NetworkServiceParamsPtr params) {",
                    '''void NetworkService::SetCmLocalServicesPolicy(
    mojom::CmLocalServicesPolicyPtr policy,
    SetCmLocalServicesPolicyCallback applied) {
  auto& local = net::cm_local_services::CurrentPolicy();
  const bool valid = cm_browser_managed_ && policy &&
      local.Apply({policy->revision, policy->guest_ports, policy->host_ports});
  if (cm_browser_managed_) {
    if (!valid) { local.Revoke(); }
    for (NetworkContext* context : network_contexts_) {
      context->CancelCmLocalDeniedRequests();
    }
  }
  std::move(applied).Run(valid);
}

void NetworkService::SetParams(mojom::NetworkServiceParamsPtr params) {''')
    if path.endswith("/network_context.h"):
        return once(source, "  net::URLRequestContext* url_request_context() { return url_request_context_; }",
                    "  void CancelCmLocalDeniedRequests();\n"
                    "  net::URLRequestContext* url_request_context() { return url_request_context_; }")
    if path.endswith("/network_context.cc"):
        source = once(source, '#include "services/network/network_context.h"',
                      '#include "services/network/network_context.h"\n'
                      '#include "services/network/cm_local_service_request.h"')
        return once(source, "void NetworkContext::CreateWebSocket(\n",
                    '''void NetworkContext::CancelCmLocalDeniedRequests() {
  std::vector<base::WeakPtr<net::URLRequest>> requests;
  if (url_request_context()) {
    for (const net::URLRequest* request : *url_request_context()->url_requests()) {
      requests.push_back(const_cast<net::URLRequest*>(request)->GetWeakPtr());
    }
  }
  for (auto request : requests) {
    if (!request) { continue; }
    auto* loader = URLLoader::ForRequest(*request);
    if (loader) {
      loader->CancelIfCmLocalDenied();
      continue;
    }
    if (!cm::LocalServiceRequestAllowed(
            *request, false)) {
      request->CancelWithError(net::ERR_NETWORK_ACCESS_DENIED);
    }
  }
  if (websocket_factory_) { websocket_factory_->CancelCmLocalDeniedConnections(); }
}

void NetworkContext::CreateWebSocket(
''')
    if path.endswith("/websocket_factory.h"):
        return once(source, "  // Returns a URLRequestContext associated with this factory.\n",
                    "  void CancelCmLocalDeniedConnections();\n\n"
                    "  // Returns a URLRequestContext associated with this factory.\n")
    if path.endswith("/websocket_factory.cc"):
        return once(source, "void WebSocketFactory::Remove(WebSocket* impl) {",
                    '''void WebSocketFactory::CancelCmLocalDeniedConnections() {
  std::vector<base::WeakPtr<WebSocket>> connections;
  for (const auto& connection : connections_) {
    connections.push_back(connection->GetCmPolicyWeakPtr());
  }
  for (auto connection : connections) {
    if (connection) { connection->CloseIfCmLocalDenied(); }
  }
}

void WebSocketFactory::Remove(WebSocket* impl) {''')
    if path.endswith("/websocket.h"):
        source = once(source, "  const GURL url_;\n", "  const GURL url_;\n  uint32_t cm_local_revision_ = 0;\n")
        return once(source, "  // Gets the WebSocket associated with this request.\n",
                    "  base::WeakPtr<WebSocket> GetCmPolicyWeakPtr() {\n"
                    "    return weak_ptr_factory_.GetWeakPtr();\n  }\n"
                    "  void CloseIfCmLocalDenied();\n\n"
                    "  // Gets the WebSocket associated with this request.\n")
    if path.endswith("/websocket.cc"):
        source = once(source, '#include "services/network/websocket.h"',
                      '#include "services/network/websocket.h"\n'
                      '#include "net/base/cm_local_service_url.h"')
        source = once(source, "  DCHECK(handshake_client_);\n",
                      "  cm_local_revision_ = net::cm_local_services::CurrentPolicy().CaptureOperationRevision(\n"
                      "      net::cm_local_services::FromUrl(url_));\n"
                      "  DCHECK(handshake_client_);\n")
        return once(source, "void WebSocket::Reset() {\n",
                    '''void WebSocket::CloseIfCmLocalDenied() {
  namespace local = net::cm_local_services;
  local::RequestContext request;
  request.destination = local::FromUrl(url_);
  request.initiator = local::FromOrigin(origin_);
  if (isolation_info_.top_frame_origin()) {
    request.top_frame = local::FromOrigin(*isolation_info_.top_frame_origin());
  } else {
    request.kind = local::ContextKind::kBackgroundWorker;
  }
  if (local::CurrentPolicy().Evaluate(request) == local::Decision::kBlock ||
      !local::CurrentPolicy().CanCompleteOperation(cm_local_revision_)) {
    Reset();
  }
}

void WebSocket::Reset() {
''')
    if path.endswith("/url_loader.h"):
        source = once(source, "  std::unique_ptr<net::URLRequest> url_request_;\n",
                      "  uint32_t cm_local_revision_ = 0;\n"
                      "  std::unique_ptr<net::URLRequest> url_request_;\n")
        return once(source, "  bool cm_background_worker() const;\n",
                    "  bool cm_background_worker() const;\n"
                    "  void CancelIfCmLocalDenied();\n")
    if path.endswith("/url_loader.cc"):
        source = once(source, '#include "services/network/url_loader.h"',
                      '#include "services/network/url_loader.h"\n'
                      '#include "net/base/cm_local_service_url.h"\n'
                      '#include "services/network/cm_local_service_request.h"')
        source = once(source, "  url_request_ = url_request_context_->CreateRequest(\n",
                      "  cm_local_revision_ = net::cm_local_services::CurrentPolicy().CaptureOperationRevision(\n"
                      "      net::cm_local_services::FromUrl(request.url));\n"
                      "  url_request_ = url_request_context_->CreateRequest(\n")
        return once(source, "void URLLoader::NotifyCompleted(int error_code) {\n", '''void URLLoader::CancelIfCmLocalDenied() {
  if (cm::LocalServiceRequestAllowed(*url_request_, cm_background_worker()) &&
      net::cm_local_services::CurrentPolicy().CanCompleteOperation(cm_local_revision_)) {
    return;
  }
  url_request_->CancelWithError(net::ERR_NETWORK_ACCESS_DENIED);
  NotifyCompleted(net::ERR_NETWORK_ACCESS_DENIED);
}

void URLLoader::NotifyCompleted(int error_code) {
''')
    raise ValueError("Unknown local-service update source: " + path)
