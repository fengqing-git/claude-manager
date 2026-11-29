"""Keep local transport namespaces separate from the ordinary proxy route."""

PATHS = (
    "net/BUILD.gn",
    "net/socket/client_socket_factory.h",
    "net/socket/client_socket_factory.cc",
    "net/socket/transport_connect_sub_job.cc",
    "net/socket/tcp_connect_job_connector.cc",
    "net/http/http_stream_factory_job.cc",
    "net/http/http_stream_factory_job_controller.cc",
    "services/network/BUILD.gn",
    "services/network/network_service_network_delegate.cc",
    "services/network/network_context.cc",
    "services/network/url_loader_factory.cc",
    "services/network/url_loader.h",
    "services/network/url_loader.cc",
    "services/network/public/mojom/network_context.mojom",
)


def apply(path, source, once):
    if path == "net/BUILD.gn":
        return once(source, '    "base/isolation_info.cc",',
                    '    "base/cm_local_service_policy.cc",\n'
                    '    "base/cm_local_service_policy.h",\n'
                    '    "base/cm_local_service_url.h",\n'
                    '    "base/isolation_info.cc",')
    if path.endswith("/client_socket_factory.h"):
        source = once(source, "class NetworkQualityEstimator;",
                      "class NetworkQualityEstimator;\nclass NetworkAnonymizationKey;")
        return once(source, "  // Returns the default ClientSocketFactory.",
                    '''  virtual std::unique_ptr<TransportClientSocket>
  CreateTransportClientSocketForDestination(
      const HostPortPair& destination,
      const NetworkAnonymizationKey& network_anonymization_key,
      const AddressList& addresses, handles::NetworkHandle target_network,
      std::unique_ptr<SocketPerformanceWatcher> socket_performance_watcher,
      NetworkQualityEstimator* network_quality_estimator,
      NetLog* net_log, const NetLogSource& source);

  // Returns the default ClientSocketFactory.''')
    if path.endswith("/client_socket_factory.cc"):
        return once(source, "// static\nClientSocketFactory* ClientSocketFactory::GetDefaultFactory()",
                    '''std::unique_ptr<TransportClientSocket>
ClientSocketFactory::CreateTransportClientSocketForDestination(
    const HostPortPair&,
    const NetworkAnonymizationKey&,
    const AddressList& addresses, handles::NetworkHandle target_network,
    std::unique_ptr<SocketPerformanceWatcher> socket_performance_watcher,
    NetworkQualityEstimator* network_quality_estimator,
    NetLog* net_log, const NetLogSource& source) {
  return CreateTransportClientSocket(
      addresses, target_network, std::move(socket_performance_watcher),
      network_quality_estimator, net_log, source);
}

// static
ClientSocketFactory* ClientSocketFactory::GetDefaultFactory()''')
    if path.endswith("/transport_connect_sub_job.cc"):
        source = once(source, '#include <utility>', '#include <utility>\n#include <type_traits>')
        source = once(source, '  const NetLogWithSource& net_log = parent_job_->net_log();',
                      '''  const auto cm_destination = std::visit([](const auto& endpoint) -> HostPortPair {
    if constexpr (std::is_same_v<std::decay_t<decltype(endpoint)>, HostPortPair>) {
      return endpoint;
    } else {
      return HostPortPair::FromSchemeHostPort(endpoint);
    }
  }, parent_job_->params_->destination());
  const NetLogWithSource& net_log = parent_job_->net_log();''')
        return once(source, 'parent_job_->client_socket_factory()->CreateTransportClientSocket(\n'
                    '          one_address,',
                    'parent_job_->client_socket_factory()->CreateTransportClientSocketForDestination(\n'
                    '          cm_destination, parent_job_->params_->network_anonymization_key(),\n'
                    '          one_address,')
    if path.endswith("/tcp_connect_job_connector.cc"):
        source = once(source, '#include <string_view>',
                      '#include <string_view>\n#include <type_traits>')
        source = once(source, '  const NetLogWithSource& net_log = parent_->net_log();',
                      '''  const auto cm_destination = std::visit([](const auto& endpoint) -> HostPortPair {
    if constexpr (std::is_same_v<std::decay_t<decltype(endpoint)>, HostPortPair>) {
      return endpoint;
    } else {
      return HostPortPair::FromSchemeHostPort(endpoint);
    }
  }, parent_->params_->destination());
  const NetLogWithSource& net_log = parent_->net_log();''')
        return once(source, 'parent_->client_socket_factory()->CreateTransportClientSocket(\n'
                    '          AddressList(*current_address_),',
                    'parent_->client_socket_factory()->CreateTransportClientSocketForDestination(\n'
                    '          cm_destination, parent_->params_->network_anonymization_key(),\n'
                    '          AddressList(*current_address_),')
    if path.endswith("/http_stream_factory_job.cc"):
        source = once(source, '#include "net/http/http_stream_factory_job.h"',
                      '#include "net/http/http_stream_factory_job.h"\n'
                      '#include "net/base/cm_local_service_policy.h"')
        source = once(source, "                                      proxy_info.is_direct()),",
                      "                                      proxy_info.is_direct() &&\n"
                      "          !(cm_local_services::CurrentPolicy().Required() &&\n"
                      "            cm_local_services::ClassifyHost(request_info_.url.host()) !=\n"
                      "                cm_local_services::HostKind::kExternal)),")
        return once(source, "             /*enable_ip_based_pooling=*/true, is_websocket_);",
                    "             enable_ip_based_pooling_for_h2_, is_websocket_);")
    if path.endswith("/http_stream_factory_job_controller.cc"):
        source = once(source, '#include "net/http/http_stream_factory_job_controller.h"',
                      '#include "net/http/http_stream_factory_job_controller.h"\n'
                      '#include "net/base/cm_local_service_policy.h"')
        anchor = "HttpStreamFactory::JobController::GetAdvertisedAltSvcInternal(\n" \
                 "    const StreamRequestInfo& request_info,\n" \
                 "    HttpStreamRequest::Delegate* delegate,\n" \
                 "    HttpStreamRequest::StreamType stream_type) {\n"
        source = once(source,
                      "      enable_ip_based_pooling_for_h2_(enable_ip_based_pooling_for_h2),",
                      "      enable_ip_based_pooling_for_h2_(enable_ip_based_pooling_for_h2 &&\n"
                      "          !(cm_local_services::CurrentPolicy().Required() &&\n"
                      "            cm_local_services::ClassifyHost(http_request_info.url.host()) !=\n"
                      "                cm_local_services::HostKind::kExternal)),")
        source = once(source,
                      "  if (session_->host_resolver()->IsHappyEyeballsV3Enabled() &&\n",
                      "  if (!(cm_local_services::CurrentPolicy().Required() &&\n"
                      "        cm_local_services::ClassifyHost(request_info_.url.host()) !=\n"
                      "            cm_local_services::HostKind::kExternal) &&\n"
                      "      session_->host_resolver()->IsHappyEyeballsV3Enabled() &&\n")
        source = once(source,
                      "    DCHECK(IsAlternateProtocolValid(alternative_service_info.protocol()));",
                      "    if (cm_local_services::CurrentPolicy().Required() &&\n"
                      "        cm_local_services::ClassifyHost(CreateAltSvcUrl(\n"
                      "            request_info.url, alternative_service_info.GetHostPortPair()).host()) !=\n"
                      "            cm_local_services::HostKind::kExternal) {\n"
                      "      continue;\n    }\n"
                      "    DCHECK(IsAlternateProtocolValid(alternative_service_info.protocol()));")
        return once(source, anchor,
                    anchor + "  if (cm_local_services::CurrentPolicy().Required() &&\n"
                    "      cm_local_services::ClassifyHost(request_info.url.host()) !=\n"
                    "          cm_local_services::HostKind::kExternal) {\n"
                    "    return AdvertisedAlternativeService();\n  }\n")
    if path == "services/network/BUILD.gn":
        anchor = '    "cm_broker_client.cc",'
        if source.count(anchor) != 2:
            raise ValueError("Expected production and standalone broker source lists")
        source = source.replace(anchor, '    "cm_local_service_request.cc",\n'
                                '    "cm_local_service_request.h",\n' + anchor)
        anchor = '    "cm_broker_protocol_unittest.cc",'
        if source.count(anchor) != 2:
            raise ValueError("Expected both network test source lists")
        return source.replace(anchor, anchor + '\n    "cm_local_service_request_unittest.cc",\n'
                              '    "cm_tcp_connect_job_unittest.cc",')
    if path.endswith("/network_service_network_delegate.cc"):
        source = once(source, '#include "services/network/network_service_network_delegate.h"',
                      '#include "services/network/network_service_network_delegate.h"\n'
                      '#include "services/network/cm_local_service_request.h"')
        return once(source, "  return net::OK;\n}\n\n"
                    "int NetworkServiceNetworkDelegate::OnBeforeStartTransaction(",
                    "  if (network_service && network_service->cm_browser_managed()) {\n"
                    "    return cm::CheckLocalServiceRequest(\n"
                    "        request, *effective_url, loader && loader->cm_background_worker(),\n"
                    "        network_service->cm_broker_client(), std::move(callback));\n"
                    "  }\n"
                    "  return net::OK;\n}\n\n"
                    "int NetworkServiceNetworkDelegate::OnBeforeStartTransaction(")
    if path.endswith("/network_context.cc"):
        source = once(source, '#include "services/network/network_context.h"',
                      '#include "services/network/network_context.h"\n'
                      '#include "net/base/cm_local_service_policy.h"')
        anchor = '  DCHECK(!require_network_anonymization_key_ ||\n'
        return once(source, anchor,
                    "  if (network_service_ && network_service_->cm_browser_managed() &&\n"
                    "      net::cm_local_services::ClassifyHost(original_url.host()) !=\n"
                    "          net::cm_local_services::HostKind::kExternal) {\n"
                    "    return;\n  }\n" + anchor)
    if path.endswith("/url_loader_factory.cc"):
        return once(source, "  if (!params_->top_frame_id) {\n",
                    "  params_->cm_background_worker = !params_->top_frame_id &&\n"
                    "      params_->request_initiator_origin_lock.has_value() &&\n"
                    "      !params_->is_trusted;\n"
                    "  if (!params_->top_frame_id) {\n")
    if path.endswith("/url_loader.h"):
        return once(source, "  using DeleteCallback = base::OnceCallback<void(URLLoader* loader)>;",
                    "  bool cm_background_worker() const;\n"
                    "  using DeleteCallback = base::OnceCallback<void(URLLoader* loader)>;")
    if path.endswith("/url_loader.cc"):
        return once(source, "int32_t URLLoader::GetProcessId() const {",
                    "bool URLLoader::cm_background_worker() const {\n"
                    "  return factory_params_->cm_background_worker;\n}\n\n"
                    "int32_t URLLoader::GetProcessId() const {")
    if path.endswith("/network_context.mojom"):
        return once(source, "struct URLLoaderFactoryParams {\n",
                    "struct URLLoaderFactoryParams {\n"
                    "  bool cm_background_worker = false;\n")
    raise ValueError("Unknown local-service network source: " + path)
