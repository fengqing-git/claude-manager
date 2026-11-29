"""Give a managed Windows network service no mDNS sockets.

`.local` lookups and WebRTC's mDNS responder bind multicast sockets directly,
bypassing the broker. Runs after windows_p2p.py, which records the managed mode.
"""

SERVICE = "services/network/network_service.cc"
CONTEXT = "services/network/network_context.cc"
PATHS = (SERVICE, CONTEXT)


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing or ambiguous Windows mDNS anchor")
    return source.replace(before, after, 1)


def apply(path, source):
    if "CmNoMdnsSockets" in source or "mDNS responder for a managed" in source:
        raise ValueError("The Windows mDNS edits are already present")
    if path == SERVICE:
        source = once(source, '#include "net/dns/host_resolver_proc.h"\n',
                      '#include "net/dns/host_resolver_proc.h"\n#include "net/dns/mdns_client.h"\n')
        anchor = "NetworkService* g_network_service = nullptr;\n"
        source = once(source, anchor, anchor + '''#if BUILDFLAG(IS_WIN)
class CmNoMdnsSockets final : public net::MDnsSocketFactory {
 public:
  void CreateSockets(
      std::vector<std::unique_ptr<net::DatagramServerSocket>>* sockets) override {}
};
#endif
''')
        anchor = "  if (cm_browser_managed_) {\n    ConfigureStubHostResolver(\n"
        return once(source, anchor, '''#if BUILDFLAG(IS_WIN)
  if (cm_browser_managed_) {
    host_resolver_manager_->SetMdnsSocketFactoryForTesting(
        std::make_unique<CmNoMdnsSockets>());
  }
#endif
''' + anchor)
    if path == CONTEXT:
        anchor = "#if BUILDFLAG(ENABLE_MDNS)\n  if (!mdns_responder_manager_) {\n"
        return once(source, anchor, '''#if BUILDFLAG(IS_WIN)
  // No mDNS responder for a managed service; its UDP sockets are refused anyway.
  if (NetworkService::IsCmBrowserManagedProcess()) {
    return;
  }
#endif
''' + anchor)
    raise ValueError("Unknown Windows mDNS source: " + path)
