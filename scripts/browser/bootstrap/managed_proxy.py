"""Give a managed browser no route but the broker, whatever proxy the host sets.

The browser process never reads the host's proxy settings, PAC or WPAD. The
managed network service resolves every request DIRECT, so proxy settings that
still reach it through prefs, policy, extensions, the command line or a custom
proxy client cannot add a hop. DIRECT means the broker, whose only way out is
the account's own proxy.
"""

FACTORY = "chrome/browser/net/proxy_service_factory.cc"
CONTEXT = "services/network/network_context.cc"
PATHS = (FACTORY, CONTEXT)
MARKER = "cm_browser_managed_proxy"

MANAGED = "network_service_ && network_service_->cm_browser_managed()"
CUSTOM_PROXY = ("  if (params_->initial_custom_proxy_config ||\n"
                "      params_->custom_proxy_config_client_receiver) {\n")
PROXY_CONFIG = """  if (!params_->initial_proxy_config &&
      !params_->proxy_config_client_receiver.is_valid()) {
    params_->initial_proxy_config =
        net::ProxyConfigWithAnnotation::CreateDirect();
  }
  builder.set_proxy_config_service(std::make_unique<ProxyConfigServiceMojo>(
      std::move(params_->proxy_config_client_receiver),
      std::move(params_->initial_proxy_config),
      std::move(params_->proxy_config_poller_client)));
"""


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing or ambiguous managed proxy anchor")
    return source.replace(before, after, 1)


def apply(path, source):
    if MARKER in source:
        raise ValueError("The managed proxy edit is already present")
    if path == FACTORY:
        source = once(source, '#include "net/proxy_resolution/proxy_config_service.h"',
                      '''#include "net/proxy_resolution/proxy_config_service.h"
#include "chrome/common/cm_browser_mode.h"
#include "net/proxy_resolution/proxy_config_service_fixed.h"
#include "net/proxy_resolution/proxy_config_with_annotation.h"''')
        return once(source, "  base_service = net::ProxyConfigService::CreateSystemProxyConfigService(",
                    f'''  // {MARKER}: the broker is a managed browser's only route; never read
  // host proxy settings, PAC or WPAD.
  if (cm_browser::IsManaged()) {{
    return tracker->CreateTrackingProxyConfigService(
        std::make_unique<net::ProxyConfigServiceFixed>(
            net::ProxyConfigWithAnnotation::CreateDirect()));
  }}
  base_service = net::ProxyConfigService::CreateSystemProxyConfigService(''')
    if path == CONTEXT:
        source = once(source, CUSTOM_PROXY,
                      f"  if ({MANAGED}) {{\n"
                      f"    // {MARKER}: no custom proxy may add another exit.\n"
                      "    params_->initial_custom_proxy_config.reset();\n"
                      "    params_->custom_proxy_config_client_receiver.reset();\n"
                      "    params_->custom_proxy_connection_observer_remote.reset();\n"
                      "  }\n" + CUSTOM_PROXY)
        return once(source, PROXY_CONFIG,
                    f"  if ({MANAGED}) {{\n"
                    f"    // {MARKER}: every request goes DIRECT to the broker, whose only\n"
                    "    // route is the account's proxy; no proxy setting can add a hop.\n"
                    "    params_->initial_proxy_config.reset();\n"
                    "    params_->proxy_config_client_receiver.reset();\n"
                    "    params_->proxy_config_poller_client.reset();\n"
                    "    builder.set_proxy_resolution_service(\n"
                    "        net::ConfiguredProxyResolutionService::CreateDirect());\n"
                    "  } else {\n" + PROXY_CONFIG + "  }\n")
    raise ValueError("Unknown managed proxy source: " + path)
