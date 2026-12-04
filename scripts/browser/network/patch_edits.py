"""Create narrowly anchored edits for the approved Chromium revision."""

from collections.abc import Mapping


PINS = {"5ff9b21a37fbc784561076fb23670ae4694bb605"}
INPUTS = (
    "content/public/browser/content_browser_client.h",
    "content/public/browser/content_browser_client.cc",
    "content/browser/network_service_instance_impl.cc",
    "services/network/public/mojom/network_service.mojom",
    "services/network/network_service.h",
    "services/network/network_service.cc",
    "services/network/network_context.cc",
    "services/network/BUILD.gn",
)


def replace_once(source: str, before: str, after: str) -> str:
    if source.count(before) != 1:
        raise ValueError("Chromium source anchor is missing or ambiguous")
    return source.replace(before, after, 1)


def edit_sources(originals: Mapping[str, str], source_names: list[str],
                 test_names: list[str]) -> dict[str, str]:
    updated = dict(originals)

    def edit(path: str, before: str, after: str) -> None:
        updated[path] = replace_once(updated[path], before, after)

    header, implementation, browser, mojom, service_h, service, context, build = INPUTS
    include = '#include "services/network/public/mojom/network_context.mojom-forward.h"\n'
    edit(header, include, include +
         '#include "services/network/public/mojom/network_service.mojom-forward.h"\n')
    declaration = "  virtual bool ShouldRunOutOfProcessSystemDnsResolution();\n"
    edit(header, declaration, declaration + "\n"
         "  virtual void ConfigureCmBrowserNetworkParams(\n"
         "      network::mojom::NetworkServiceParams* params);\n")
    marker = "bool ContentBrowserClient::ShouldRunOutOfProcessSystemDnsResolution() {\n"
    edit(implementation, marker,
         "void ContentBrowserClient::ConfigureCmBrowserNetworkParams(\n"
         "    network::mojom::NetworkServiceParams* params) {}\n\n" + marker)
    edit(browser, "  return network_service_params;\n",
         "  GetContentClient()->browser()->ConfigureCmBrowserNetworkParams(\n"
         "      network_service_params.get());\n"
         "  return network_service_params;\n")
    edit(mojom, "struct NetworkServiceParams {\n",
         "struct NetworkServiceParams {\n"
         "  bool cm_browser_managed = false;\n"
         "  handle<platform>? cm_browser_endpoint;\n\n")
    include = '#include "services/network/devtools_durable_msg_collector.h"\n'
    edit(service_h, include,
         '#include "services/network/cm_broker_client.h"\n' + include)
    getter = "  bool quic_disabled() const { return quic_disabled_; }\n"
    edit(service_h, getter, getter + "\n"
         "  bool cm_browser_managed() const { return cm_browser_managed_; }\n"
         "  scoped_refptr<cm::BrokerClient> cm_broker_client() const {\n"
         "    return cm_broker_client_;\n"
         "  }\n")
    edit(service_h, "  bool quic_disabled_ = false;\n",
         "  bool cm_browser_managed_ = false;\n"
         "  scoped_refptr<cm::BrokerClient> cm_broker_client_;\n"
         "  bool quic_disabled_ = false;\n")
    include = '#include "services/network/network_service.h"\n'
    edit(service, include, include + "\n"
         '#include "services/network/cm_broker_dns.h"\n')
    edit(service, "  initialized_ = true;\n",
         "  cm_browser_managed_ = params->cm_browser_managed;\n"
         "  if (cm_browser_managed_) {\n"
         "    CHECK(params->cm_browser_endpoint.is_valid());\n"
         "    CHECK(!params->system_dns_resolver);\n"
         "    cm_broker_client_ = cm::BrokerClient::Create(\n"
         "        std::move(params->cm_browser_endpoint));\n"
         "    CHECK(cm_broker_client_->is_connected());\n"
         "    cm::InstallDnsOverride(cm_broker_client_);\n"
         "    quic_disabled_ = true;\n"
         "  } else {\n"
         "    CHECK(!params->cm_browser_endpoint.is_valid());\n"
         "  }\n\n"
         "  initialized_ = true;\n")
    # The resolver must not start with its own DNS client before the
    # configuration below turns it off.
    edit(service, "  host_resolver_options.insecure_dns_mode = params->initial_insecure_dns_mode;\n",
         "  host_resolver_options.insecure_dns_mode = cm_browser_managed_\n"
         "      ? net::InsecureDnsMode::kDisabled : params->initial_insecure_dns_mode;\n")
    marker = "  host_resolver_factory_ = std::make_unique<net::HostResolver::Factory>();\n"
    edit(service, marker, marker + "\n"
         "  if (cm_browser_managed_) {\n"
         "    ConfigureStubHostResolver(\n"
         "        net::InsecureDnsMode::kDisabled,\n"
         "        host_resolver_manager_->IsHappyEyeballsV3Enabled(),\n"
         "        net::SecureDnsMode::kOff, net::DnsOverHttpsConfig(), false, {});\n"
         "  }\n")
    marker = "void NetworkService::SetParams(mojom::NetworkServiceParamsPtr params) {\n"
    edit(service, marker, marker +
         "  CHECK(!params->cm_browser_managed || !initialized_);\n")
    marker = "    const std::vector<net::IPEndPoint>& fallback_doh_nameservers) {\n"
    edit(service, marker, marker +
         "  if (cm_browser_managed_) {\n"
         "    insecure_dns_mode = net::InsecureDnsMode::kDisabled;\n"
         "    secure_dns_mode = net::SecureDnsMode::kOff;\n"
         "    additional_dns_types_enabled = false;\n"
         "  }\n")
    edit(service, "  overrides.dns_over_https_config = dns_over_https_config;\n",
         "  overrides.dns_over_https_config = cm_browser_managed_\n"
         "      ? net::DnsOverHttpsConfig() : dns_over_https_config;\n")
    edit(service,
         "  overrides.allow_dns_over_https_upgrade =\n"
         "      base::FeatureList::IsEnabled(features::kDnsOverHttpsUpgrade);\n",
         "  overrides.allow_dns_over_https_upgrade = !cm_browser_managed_ &&\n"
         "      base::FeatureList::IsEnabled(features::kDnsOverHttpsUpgrade);\n")
    edit(service, "  overrides.fallback_doh_nameservers = fallback_doh_nameservers;\n",
         "  overrides.fallback_doh_nameservers = cm_browser_managed_\n"
         "      ? std::vector<net::IPEndPoint>() : fallback_doh_nameservers;\n")
    include = '#include "services/network/network_context.h"\n'
    edit(context, include, include + "\n"
         '#include "services/network/cm_client_socket_factory.h"\n')
    edit(context, "  if (params_->socket_brokers) {\n"
         "    builder.set_client_socket_factory(\n",
         "  if (params_->socket_brokers &&\n"
         "      !(network_service_ && network_service_->cm_browser_managed())) {\n"
         "    builder.set_client_socket_factory(\n")
    marker = "  auto result =\n      URLRequestContextOwner(std::move(pref_service), builder.Build());\n"
    edit(context, marker,
         "  if (network_service_ && network_service_->cm_browser_managed()) {\n"
         "    CHECK(!is_network_bound);\n"
         "    auto client = network_service_->cm_broker_client();\n"
         "    CHECK(client);\n"
         "    builder.set_client_socket_factory(\n"
         "        std::make_unique<cm::ClientSocketFactory>(std::move(client)));\n"
         "  }\n" + marker)
    marker = 'component("network_service") {\n  sources = [\n'
    edit(build, marker, marker + "".join(f'    "{name}",\n' for name in source_names))
    marker = 'source_set("tests") {\n  testonly = true\n\n  sources = [\n'
    edit(build, marker, marker + "".join(f'    "{name}",\n' for name in test_names))
    edit(build, 'import("//testing/libfuzzer/fuzzer_test.gni")\n',
         'import("//testing/libfuzzer/fuzzer_test.gni")\nimport("//testing/test.gni")\n')
    updated[build] += '''
test("cm_browser_network_unittests") {
  sources = [
''' + "".join(f'    "{name}",\n' for name in source_names + test_names) + '''  ]
  defines = [ "IS_NETWORK_SERVICE_IMPL" ]
  deps = [
    "//base",
    "//base/test:run_all_unittests",
    "//base/test:test_support",
    "//mojo/public/cpp/platform",
    "//net",
    "//testing/gtest",
  ]
}
'''
    return updated
