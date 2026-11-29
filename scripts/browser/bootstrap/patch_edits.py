"""Narrow Chrome-layer edits; network and Blink implementations are separate patches."""

import diagnostic_build
import regional
import geolocation

CORE_INPUTS = (
    "chrome/app/chrome_main_delegate.cc",
    "chrome/common/BUILD.gn",
    "chrome/common/renderer_configuration.mojom",
    "chrome/browser/BUILD.gn",
    "chrome/browser/chrome_content_browser_client.h",
    "chrome/browser/chrome_content_browser_client.cc",
    "chrome/browser/chrome_browser_main.cc",
    "chrome/browser/profiles/renderer_updater.cc",
    "chrome/renderer/chrome_content_renderer_client.cc",
    "chrome/renderer/chrome_render_thread_observer.h",
    "chrome/renderer/chrome_render_thread_observer.cc",
)
INPUTS = tuple(dict.fromkeys((*CORE_INPUTS, *regional.INPUTS, *geolocation.INPUTS)))


def replace_once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("A Chrome bootstrap anchor is missing or ambiguous")
    return source.replace(before, after, 1)


def add_include(source, anchor, header):
    return replace_once(source, anchor, anchor + '#include "' + header + '"\n')


def edit_sources(originals):
    changed = dict(originals)

    def edit(path, before, after):
        changed[path] = replace_once(changed[path], before, after)

    def include(path, anchor, header):
        changed[path] = add_include(changed[path], anchor, header)

    delegate, common, mojom, browser, client_h, client, main, updater, renderer, observer_h, observer = CORE_INPUTS
    include(delegate, '#include "chrome/app/chrome_main_delegate.h"\n', "chrome/common/cm_browser_mode.h")
    edit(delegate, "std::optional<int> ChromeMainDelegate::BasicStartupComplete() {\n",
         "std::optional<int> ChromeMainDelegate::BasicStartupComplete() {\n"
         "  if (!cm_browser::Initialize()) {\n"
         "    return CHROME_RESULT_CODE_UNSUPPORTED_PARAM;\n"
         "  }\n")
    edit(delegate,
         "std::optional<int> ChromeMainDelegate::PostEarlyInitialization(\n"
         "    InvokedIn invoked_in) {\n",
         "std::optional<int> ChromeMainDelegate::PostEarlyInitialization(\n"
         "    InvokedIn invoked_in) {\n"
         "  if (!cm_browser::CompleteInitialization()) {\n"
         "    return CHROME_RESULT_CODE_UNSUPPORTED_PARAM;\n"
         "  }\n")
    additions = "".join('    "' + name + '",\n' for name in (
        "cm_browser_config.cc", "cm_browser_config.h", "cm_browser_ipc.cc", "cm_browser_ipc.h", "cm_browser_mode.cc", "cm_browser_mode.h"))
    edit(common, '    "common_message_generator.cc",\n', additions + '    "common_message_generator.cc",\n')
    edit(common, '    libs = [ "wintrust.lib" ]\n',
         '    libs = [ "wintrust.lib", "mincore.lib" ]\n')
    edit(common, '    "//base:base_static",\n', '    "//mojo/public/cpp/platform",\n    "//mojo/public/cpp/system",\n    "//base:base_static",\n')
    edit(common, 'import("//testing/libfuzzer/fuzzer_test.gni")\n',
         'import("//testing/libfuzzer/fuzzer_test.gni")\nimport("//testing/test.gni")\n')
    edit(common, 'assert(enable_supervised_users)\n',
         'declare_args() {\n  cm_browser_gate_build = false\n}\n\n'
         'assert(enable_supervised_users)\n')
    edit(common, '    "CHROME_ENABLE_LOGGING_BY_DEFAULT=$chrome_enable_logging_by_default",\n',
         '    "CM_BROWSER_GATE_BUILD=$cm_browser_gate_build",\n'
         '    "CHROME_ENABLE_LOGGING_BY_DEFAULT=$chrome_enable_logging_by_default",\n')
    changed[common] += '''
test("cm_browser_bootstrap_unittests") {
  sources = [
    "cm_browser_config.cc",
    "cm_browser_config_test.cc",
    "cm_browser_debug_pipe_test.cc",
    "cm_browser_ipc.cc",
    "cm_browser_mode.cc",
  ]
  deps = [
    ":buildflags",
    "//base",
    "//base/test:run_all_unittests",
    "//mojo/public/cpp/platform",
    "//mojo/public/cpp/system",
    "//testing/gtest",
    "//url",
  ]
  if (is_win) {
    libs = [ "mincore.lib" ]
  }
}
'''
    edit(mojom, "  SetInitialConfiguration(\n      bool is_incognito_process,",
         "  SetInitialConfiguration(\n      bool cm_browser_managed,\n"
         "      array<uint8, 32> cm_browser_seed,\n      bool is_incognito_process,")
    edit(browser, '    "chrome_browser_main.cc",\n',
         '    "cm_browser_control.cc",\n    "cm_browser_control.h",\n    "chrome_browser_main.cc",\n')
    edit(client_h, "  void OnNetworkServiceCreated(\n",
         "  void ConfigureCmBrowserNetworkParams(\n"
         "      network::mojom::NetworkServiceParams* params) override;\n"
         "  void OnNetworkServiceCreated(\n")
    include(client, '#include "chrome/browser/chrome_content_browser_client.h"\n', "chrome/common/cm_browser_mode.h")
    include(client, '#include "chrome/browser/chrome_content_browser_client.h"\n', "services/network/public/mojom/network_service.mojom.h")
    edit(client, "void ChromeContentBrowserClient::ConfigureNetworkContextParams(\n",
         "void ChromeContentBrowserClient::ConfigureCmBrowserNetworkParams(\n"
         "    network::mojom::NetworkServiceParams* params) {\n"
         "  CHECK(cm_browser::IsManaged());\n"
         "  params->cm_browser_managed = true;\n"
         "  params->system_dns_resolver.reset();\n"
         "  params->cm_browser_endpoint = cm_browser::TakeNetworkEndpoint();\n"
         "}\n\n"
         "void ChromeContentBrowserClient::ConfigureNetworkContextParams(\n")
    include(main, '#include "chrome/browser/chrome_browser_main.h"\n', "chrome/browser/cm_browser_control.h")
    edit(main, '  TRACE_EVENT0("startup", "ChromeBrowserMainParts::PostBrowserStart");\n',
         '  TRACE_EVENT0("startup", "ChromeBrowserMainParts::PostBrowserStart");\n'
         '  cm_browser::StartControlOnUIThread();\n')
    include(updater, '#include "chrome/browser/profiles/renderer_updater.h"\n', "chrome/common/cm_browser_mode.h")
    edit(updater, "  renderer_configuration->SetInitialConfiguration(\n      is_off_the_record_,",
         "  CHECK(cm_browser::IsManaged());\n"
         "  const auto& seed = cm_browser::FingerprintSeed();\n"
         "  renderer_configuration->SetInitialConfiguration(\n"
         "      true, std::vector<uint8_t>(seed.begin(), seed.end()),\n      is_off_the_record_,")
    include(renderer, '#include "chrome/renderer/chrome_content_renderer_client.h"\n', "third_party/blink/public/platform/web_account_fingerprint.h")
    edit(renderer, "void ChromeContentRendererClient::RenderThreadStarted() {\n",
         "void ChromeContentRendererClient::RenderThreadStarted() {\n"
         "  blink::WebAccountFingerprint::RequireConfiguration();\n")
    edit(observer_h, "#include <memory>\n", "#include <memory>\n#include <vector>\n#include <cstdint>\n")
    edit(observer_h, "  void SetInitialConfiguration(\n      bool is_incognito_process,",
         "  void SetInitialConfiguration(\n      bool cm_browser_managed,\n"
         "      const std::vector<uint8_t>& cm_browser_seed,\n      bool is_incognito_process,")
    edit(observer_h, "  // content::RenderThreadObserver:\n",
         "  bool cm_fingerprint_configured_ = false;\n\n  // content::RenderThreadObserver:\n")
    include(observer, '#include "chrome/renderer/chrome_render_thread_observer.h"\n', "third_party/blink/public/platform/web_account_fingerprint.h")
    edit(observer, '#include "chrome/renderer/chrome_render_thread_observer.h"\n',
         '#include "chrome/renderer/chrome_render_thread_observer.h"\n\n#include <array>\n#include <algorithm>\n')
    edit(observer, "void ChromeRenderThreadObserver::SetInitialConfiguration(\n    bool is_incognito_process,",
         "void ChromeRenderThreadObserver::SetInitialConfiguration(\n"
         "    bool cm_browser_managed,\n    const std::vector<uint8_t>& cm_browser_seed,\n"
         "    bool is_incognito_process,")
    edit(observer, "  if (content_settings_manager)\n",
         "  CHECK(cm_browser_managed);\n"
         "  CHECK(!cm_fingerprint_configured_);\n"
         "  CHECK_EQ(cm_browser_seed.size(), 32u);\n"
         "  std::array<uint8_t, 32> seed;\n"
         "  std::ranges::copy(cm_browser_seed, seed.begin());\n"
         "  blink::WebAccountFingerprint::Configure(seed);\n"
         "  cm_fingerprint_configured_ = true;\n"
         "  if (content_settings_manager)\n")
    for path in regional.INPUTS:
        changed[path] = regional.edit(path, changed[path], replace_once)
    for path in geolocation.INPUTS:
        changed[path] = geolocation.edit(path, changed[path], replace_once)
    changed[common] = regional.common(
        geolocation.common(diagnostic_build.common(changed[common], replace_once), replace_once), replace_once)
    return changed
