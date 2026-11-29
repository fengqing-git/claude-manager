"""Validate immutable launch grants and propagate live per-process snapshots."""

PATHS = (
    "chrome/common/cm_browser_config.h",
    "chrome/common/cm_browser_config.cc",
    "chrome/common/cm_browser_mode.cc",
    "chrome/common/BUILD.gn",
    "chrome/browser/BUILD.gn",
    "chrome/browser/chrome_content_browser_client.cc",
    "chrome/common/renderer_configuration.mojom",
    "chrome/renderer/chrome_render_thread_observer.h",
    "chrome/renderer/chrome_render_thread_observer.cc",
    "chrome/renderer/chrome_content_renderer_client.cc",
    "chrome/browser/profiles/renderer_updater.cc",
    "services/network/public/mojom/network_service.mojom",
)


def include(source, anchor, header, once):
    return once(source, '#include "' + anchor + '"',
                '#include "' + anchor + '"\n#include "' + header + '"')


def apply(path, source, once):
    if path.endswith("/cm_browser_config.h"):
        source = include(source, "url/gurl.h", "net/base/cm_local_service_policy.h", once)
        return once(source, "struct Configuration {\n",
                    "struct Configuration {\n"
                    "  net::cm_local_services::Snapshot local_services{1, {}, {}};\n")
    if path.endswith("/cm_browser_config.cc"):
        source = include(source, "chrome/common/cm_browser_config.h",
                         "chrome/common/cm_browser_local_service_wire.h", once)
        source = once(source, "required != 13", "(required != 13 && required != 16)")
        return once(source, "  Configuration result;\n",
                    "  Configuration result;\n"
                    "  if (required == 16) {\n"
                    "    auto local = ReadLocalServiceSnapshot(*object);\n"
                    "    if (!local) { return std::nullopt; }\n"
                    "    result.local_services = std::move(*local);\n"
                    "  }\n")
    if path.endswith("/cm_browser_mode.cc"):
        source = include(source, "chrome/common/cm_browser_mode.h",
                         "net/base/cm_local_service_policy.h", once)
        source = once(source, "const std::string& Timezone() {",
                      "const std::string& InterfaceLanguage() {\n"
                      "  CHECK(IsManaged());\n"
                      "  return GetState().configuration->ui_language;\n"
                      "}\n\n"
                      "const std::string& Timezone() {")
        return once(source, "  return CompleteConfiguration(*GetState().configuration);",
                    "  auto& policy = net::cm_local_services::CurrentPolicy();\n"
                    "  policy.RequireConfiguration();\n"
                    "  return policy.Apply(GetState().configuration->local_services) &&\n"
                    "      CompleteConfiguration(*GetState().configuration);")
    if path == "chrome/common/BUILD.gn":
        source = once(source, '    "cm_browser_config.h",',
                      '    "cm_browser_config.h",\n'
                      '    "cm_browser_local_service_wire.cc",\n'
                      '    "cm_browser_local_service_wire.h",\n'
                      '    "cm_lan_access_page.cc",\n'
                      '    "cm_lan_access_page.h",')
        return once(source, '    "cm_browser_config_test.cc",',
                    '    "cm_browser_config_test.cc",\n'
                    '    "cm_browser_local_service_wire.cc",\n'
                    '    "cm_browser_local_service_wire_test.cc",\n'
                    '    "cm_lan_access_page.cc",\n'
                    '    "cm_lan_access_page_test.cc",')
    if path == "chrome/browser/BUILD.gn":
        return once(source, '    "cm_browser_control.h",',
                    '    "cm_browser_control.h",\n'
                    '    "cm_browser_local_services.cc",\n'
                    '    "cm_browser_local_services.h",\n'
                    '    "cm_local_service_navigation.cc",\n'
                    '    "cm_local_service_navigation.h",\n'
                    '    "cm_lan_access_navigation.cc",\n'
                    '    "cm_lan_access_navigation.h",')
    if path.endswith("/chrome_content_browser_client.cc"):
        source = include(source, "chrome/browser/chrome_content_browser_client.h",
                         "chrome/browser/cm_browser_local_services.h", once)
        return once(source, "  params->cm_browser_managed = true;\n",
                    "  params->cm_browser_managed = true;\n"
                    "  params->cm_local_services = cm_browser::LocalServicesMojoSnapshot();\n")
    if path.endswith("/renderer_configuration.mojom"):
        source = once(source, 'module chrome.mojom;\n',
                      'module chrome.mojom;\n\n'
                      'import "services/network/public/mojom/network_service.mojom";\n')
        source = once(source, "      array<uint8, 32> cm_browser_seed,\n",
                      "      array<uint8, 32> cm_browser_seed,\n"
                      "      network.mojom.CmLocalServicesPolicy cm_local_services,\n")
        return once(source, "interface RendererConfiguration {\n",
                    "interface RendererConfiguration {\n"
                    "  SetCmLocalServicesPolicy(network.mojom.CmLocalServicesPolicy policy)\n"
                    "      => (bool applied);\n")
    if path.endswith("/chrome_render_thread_observer.h"):
        source = once(source, "      const std::vector<uint8_t>& cm_browser_seed,\n",
                      "      const std::vector<uint8_t>& cm_browser_seed,\n"
                      "      network::mojom::CmLocalServicesPolicyPtr cm_local_services,\n")
        return once(source, "  // chrome::mojom::RendererConfiguration:\n",
                    "  // chrome::mojom::RendererConfiguration:\n"
                    "  void SetCmLocalServicesPolicy(\n"
                    "      network::mojom::CmLocalServicesPolicyPtr policy,\n"
                    "      SetCmLocalServicesPolicyCallback applied) override;\n")
    if path.endswith("/chrome_render_thread_observer.cc"):
        source = include(source, "chrome/renderer/chrome_render_thread_observer.h",
                         "net/base/cm_local_service_policy.h", once)
        source = include(source, "net/base/cm_local_service_policy.h",
                         "services/network/public/mojom/network_service.mojom.h", once)
        source = once(source, "    const std::vector<uint8_t>& cm_browser_seed,\n",
                      "    const std::vector<uint8_t>& cm_browser_seed,\n"
                      "    network::mojom::CmLocalServicesPolicyPtr cm_local_services,\n")
        source = once(source, "  CHECK(cm_browser_managed);\n",
                      "  CHECK(cm_browser_managed);\n"
                      "  CHECK(cm_local_services);\n"
                      "  CHECK(net::cm_local_services::CurrentPolicy().Apply(\n"
                      "      {cm_local_services->revision, cm_local_services->guest_ports,\n"
                      "       cm_local_services->host_ports}));\n")
        return once(source, "void ChromeRenderThreadObserver::SetConfiguration(\n",
                    "void ChromeRenderThreadObserver::SetCmLocalServicesPolicy(\n"
                    "    network::mojom::CmLocalServicesPolicyPtr policy,\n"
                    "    SetCmLocalServicesPolicyCallback applied) {\n"
                    "  const bool valid = policy &&\n"
                    "      net::cm_local_services::CurrentPolicy().Apply(\n"
                    "          {policy->revision, policy->guest_ports, policy->host_ports});\n"
                    "  if (!valid) { net::cm_local_services::CurrentPolicy().Revoke(); }\n"
                    "  std::move(applied).Run(valid);\n"
                    "}\n\n"
                    "void ChromeRenderThreadObserver::SetConfiguration(\n")
    if path.endswith("/chrome_content_renderer_client.cc"):
        source = include(source, "chrome/renderer/chrome_content_renderer_client.h",
                         "net/base/cm_local_service_policy.h", once)
        return once(source, "  blink::WebAccountFingerprint::RequireConfiguration();\n",
                    "  blink::WebAccountFingerprint::RequireConfiguration();\n"
                    "  net::cm_local_services::CurrentPolicy().RequireConfiguration();\n")
    if path.endswith("/renderer_updater.cc"):
        source = include(source, "chrome/browser/profiles/renderer_updater.h",
                         "chrome/browser/cm_browser_local_services.h", once)
        source = include(source, "services/network/public/cpp/features.h",
                         "services/network/public/mojom/network_service.mojom.h", once)
        return once(source, "      true, std::vector<uint8_t>(seed.begin(), seed.end()),\n",
                    "      true, std::vector<uint8_t>(seed.begin(), seed.end()),\n"
                    "      cm_browser::LocalServicesMojoSnapshot(),\n")
    if path.endswith("/network_service.mojom"):
        source = once(source, "struct NetworkServiceParams {\n",
                      "struct CmLocalServicesPolicy {\n"
                      "  uint32 revision;\n"
                      "  array<uint16> guest_ports;\n"
                      "  array<uint16> host_ports;\n};\n\n"
                      "struct NetworkServiceParams {\n"
                      "  CmLocalServicesPolicy? cm_local_services;\n")
        return once(source, "  SetParams(NetworkServiceParams params);\n",
                    "  SetParams(NetworkServiceParams params);\n"
                    "  SetCmLocalServicesPolicy(CmLocalServicesPolicy policy)\n"
                    "      => (bool applied);\n")
    raise ValueError("Unknown local-service configuration source: " + path)
