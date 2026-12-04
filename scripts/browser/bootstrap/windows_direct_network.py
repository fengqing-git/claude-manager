"""Close managed Windows paths that reach the network outside chrome.exe or the broker.

WFP matches chrome.exe, so work done by another process is not covered: BITS
downloads, SSPI handing the host identity to lsass, and file URLs resolving
through the kernel redirector. Media Router's LAN discovery bypasses the broker from
chrome.exe itself: on Windows it starts mDNS at startup when the firewall allows.
"""

UPDATER = "chrome/browser/component_updater/chrome_component_updater_configurator.cc"
AUTH = "chrome/browser/net/system_network_context_manager.cc"
FILES = "content/browser/loader/file_url_loader_factory.cc"
MEDIA_ROUTER = "chrome/browser/media/router/media_router_feature.cc"
SERVICE_DISCOVERY = "chrome/browser/local_discovery/service_discovery_client_mdns.cc"
PATHS = (UPDATER, AUTH, FILES, MEDIA_ROUTER, SERVICE_DISCOVERY)
MANAGED_SWITCH = "cm-browser-account-geolocation"
INCLUDE = '#include "chrome/common/cm_browser_mode.h"'
FILE_ENTRY_POINTS = (
    "void FileURLLoaderFactory::CreateLoaderAndStartInternal(\n"
    "    const network::ResourceRequest request,\n"
    "    network::mojom::FetchResponseType response_type,\n"
    "    mojo::PendingReceiver<network::mojom::URLLoader> loader,\n"
    "    mojo::PendingRemote<network::mojom::URLLoaderClient> client) {\n",
    "void CreateFileURLLoaderBypassingSecurityChecks(\n"
    "    const network::ResourceRequest& request,\n"
    "    mojo::PendingReceiver<network::mojom::URLLoader> loader,\n"
    "    mojo::PendingRemote<network::mojom::URLLoaderClient> client,\n"
    "    std::unique_ptr<FileURLLoaderObserver> observer,\n"
    "    bool allow_directory_listing,\n"
    "    scoped_refptr<net::HttpResponseHeaders> extra_response_headers) {\n",
)
FILE_REFUSAL = f'''#if BUILDFLAG(IS_WIN)
  // File URLs can resolve through mapped drives or reparse points outside the broker.
  if (base::CommandLine::ForCurrentProcess()->HasSwitch(
          "{MANAGED_SWITCH}")) {{
    mojo::Remote<network::mojom::URLLoaderClient>(std::move(client))
        ->OnComplete(network::URLLoaderCompletionStatus(net::ERR_ACCESS_DENIED));
    return;
  }}
#endif
'''


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing or ambiguous Windows direct network anchor")
    return source.replace(before, after, 1)


def apply(path, source):
    if "cm_browser::" in source or MANAGED_SWITCH in source:
        raise ValueError("The Windows direct network edits are already present")
    if path == UPDATER:
        source = once(source, '#include "chrome/common/chrome_paths.h"',
                      '#include "chrome/common/chrome_paths.h"\n' + INCLUDE)
        anchor = ("bool ChromeConfigurator::EnabledBackgroundDownloader() const {\n"
                  "  DCHECK_CALLED_ON_VALID_SEQUENCE(sequence_checker_);\n")
        return once(source, anchor, anchor + '''#if BUILDFLAG(IS_WIN)
  // BITS downloads from its own service over the host's network.
  if (cm_browser::IsManaged()) {
    return false;
  }
#endif
''')
    if path == AUTH:
        source = once(source, '#include "chrome/common/chrome_version.h"',
                      '#include "chrome/common/chrome_version.h"\n' + INCLUDE)
        anchor = ("  auth_dynamic_params->server_allowlist =\n"
                  "      local_state->GetString(prefs::kAuthServerAllowlist);\n")
        return once(source, anchor, '''#if BUILDFLAG(IS_WIN)
  // NTLM and Negotiate use SSPI: they present the host's Windows identity and
  // can make lsass contact a domain controller outside the broker.
  if (cm_browser::IsManaged()) {
    std::erase_if(*auth_dynamic_params->allowed_schemes,
                  [](const std::string& scheme) {
                    return scheme != "basic" && scheme != "digest";
                  });
    auth_dynamic_params->patterns_allowed_to_use_all_schemes.clear();
    auth_dynamic_params->patterns_allowed_to_use_all_schemes_for_proxies.clear();
  }
#endif
''' + anchor)
    if path == FILES:
        for anchor in FILE_ENTRY_POINTS:
            source = once(source, anchor, anchor + FILE_REFUSAL)
        return source
    if path == MEDIA_ROUTER:
        source = once(source, '#include "chrome/common/chrome_switches.h"',
                      '#include "chrome/common/chrome_switches.h"\n' + INCLUDE)
        anchor = "bool MediaRouterEnabled(content::BrowserContext* context) {\n"
        return once(source, anchor, anchor + '''#if BUILDFLAG(IS_WIN)
  // LAN discovery and Cast sockets cannot use the broker, and mDNS would start
  // at launch. The same stock path as the EnableMediaRouter policy.
  if (cm_browser::IsManaged()) {
    return false;
  }
#endif
''')
    if path == SERVICE_DISCOVERY:
        source = once(source, '#include "chrome/browser/local_discovery/service_discovery_client_impl.h"',
                      '#include "chrome/browser/local_discovery/service_discovery_client_impl.h"\n' + INCLUDE)
        anchor = ("  void CreateSockets(std::vector<std::unique_ptr<net::DatagramServerSocket>>*\n"
                  "                         sockets) override {\n")
        return once(source, anchor, anchor + '''#if BUILDFLAG(IS_WIN)
    // DevTools device discovery and chrome.mdns get no multicast sockets.
    if (cm_browser::IsManaged()) {
      return;
    }
#endif
''')
    raise ValueError("Unknown Windows direct network source: " + path)
