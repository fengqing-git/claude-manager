"""Refuse WebRTC UDP sockets in a managed Windows network service.

macOS denies them through the controlled-spawn marker; Windows has no spawn
broker, so the network service records its managed mode for the process.
"""

SERVICE_H = "services/network/network_service.h"
SERVICE = "services/network/network_service.cc"
UDP = "services/network/p2p/socket_udp.cc"
PATHS = (SERVICE_H, SERVICE, UDP)


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing or ambiguous Windows WebRTC anchor")
    return source.replace(before, after, 1)


def apply(path, source):
    if "IsCmBrowserManagedProcess" in source or "g_cm_browser_managed_process" in source:
        raise ValueError("The Windows WebRTC edits are already present")
    if path == SERVICE_H:
        anchor = "  bool cm_browser_managed() const { return cm_browser_managed_; }\n"
        return once(source, anchor, anchor +
                    "#if BUILDFLAG(IS_WIN)\n"
                    "  static bool IsCmBrowserManagedProcess();\n"
                    "#endif\n")
    if path == SERVICE:
        source = once(source, "#include <algorithm>\n", "#include <algorithm>\n#include <atomic>\n")
        anchor = "NetworkService* g_network_service = nullptr;\n"
        source = once(source, anchor, anchor +
                      "#if BUILDFLAG(IS_WIN)\n"
                      "constinit std::atomic<bool> g_cm_browser_managed_process{false};\n"
                      "#endif\n")
        anchor = "  cm_browser_managed_ = params->cm_browser_managed;\n"
        source = once(source, anchor, anchor +
                      "#if BUILDFLAG(IS_WIN)\n"
                      "  if (cm_browser_managed_) {\n"
                      "    g_cm_browser_managed_process.store(true);\n"
                      "  }\n"
                      "#endif\n")
        anchor = "void NetworkService::SetParams(mojom::NetworkServiceParamsPtr params) {\n"
        return once(source, anchor,
                    "#if BUILDFLAG(IS_WIN)\n"
                    "// static\n"
                    "bool NetworkService::IsCmBrowserManagedProcess() {\n"
                    "  return g_cm_browser_managed_process.load();\n"
                    "}\n"
                    "#endif\n\n" + anchor)
    if path == UDP:
        source = once(source, '#include "build/build_config.h"', '''#include "build/build_config.h"
#if BUILDFLAG(IS_WIN)
#include "services/network/network_service.h"
#endif''')
        return once(source, '''  DCHECK(!socket_);
  DCHECK((min_port == 0 && max_port == 0) || min_port > 0);''', '''#if BUILDFLAG(IS_WIN)
  if (NetworkService::IsCmBrowserManagedProcess()) {
    OnError();
    return;
  }
#endif
  DCHECK(!socket_);
  DCHECK((min_port == 0 && max_port == 0) || min_port > 0);''')
    raise ValueError("Unknown Windows WebRTC source: " + path)
