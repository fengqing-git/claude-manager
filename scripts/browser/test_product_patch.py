"""Offline contracts for the layered product patch; Chromium is never built or run."""

import os
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(HERE / "build"))
import apply_patches
import macos_spawn_patch
import platforms
import product_layers
import product_patch
import recipe_patch
import ui_frame_diagnostics
from bootstrap import control_session, managed_proxy, windows_control, windows_crash
from bootstrap import windows_direct_network, windows_elevation
from bootstrap import windows_geolocation, windows_host_state, windows_launch
from bootstrap import windows_regional, windows_shell
from bootstrap import windows_import, windows_integration, windows_notifications
from bootstrap import windows_policy, windows_webauthn
from network import windows_mdns, windows_p2p

MAC, WIN = product_layers.MACOS, product_layers.WINDOWS
SPAWN_PATHS = {p for r in macos_spawn_patch.RECIPES for p in r.PATHS} | set(macos_spawn_patch.ADDITIONS)
WINDOWS_PATHS = {windows_geolocation.PATH, *windows_regional.PATHS, *windows_p2p.PATHS,
                 *windows_control.PATHS, *windows_shell.PATHS, *windows_crash.PATHS,
                 *windows_mdns.PATHS, *windows_host_state.PATHS,
                 *windows_direct_network.PATHS, *windows_launch.PATHS,
                 *windows_policy.PATHS, *windows_webauthn.PATHS,
                 *windows_notifications.PATHS, *windows_integration.PATHS, *windows_import.PATHS,
                 *windows_elevation.PATHS}

GEOLOCATION_FIXTURE = '''#include "chrome/browser/permissions/system/system_permission_settings.h"

class PlatformHandleImpl : public PlatformHandle {
  bool CanPrompt(ContentSettingsType type) override {
    return false;
  }
  bool IsDenied(ContentSettingsType type) override {
    return false;
  }
  bool IsAllowed(ContentSettingsType type) override {
    return true;
  }
  void OpenSystemSettings(content::WebContents* web_contents,
                          ContentSettingsType type) override {
  }
  void Request(ContentSettingsType type,
               SystemPermissionResponseCallback callback) override {
  }
};
'''
LOCALE_FIXTURE = '''std::string GetApplicationLocaleInternal(std::string_view pref_locale) {
  for (const LanguageTag& candidate : GetCandidates()) {
  }
}
'''
SERVICE_H_FIXTURE = "  bool cm_browser_managed() const { return cm_browser_managed_; }\n"
SERVICE_FIXTURE = '''#include <algorithm>
NetworkService* g_network_service = nullptr;
  cm_browser_managed_ = params->cm_browser_managed;
void NetworkService::SetParams(mojom::NetworkServiceParamsPtr params) {
'''
SHELL_WIN_FIXTURE = '''#include "chrome/browser/platform_util_internal.h"
void ShowItemInFolder(Profile* profile, const base::FilePath& full_path) {
}
void PlatformOpenVerifiedItem(const base::FilePath& path, OpenItemType type) {
}
void OpenFileWithDialog(const base::FilePath& full_path) {
  CHECK_CURRENTLY_ON(BrowserThread::UI);
}
void OpenExternal(const GURL& url) {
  CHECK_CURRENTLY_ON(BrowserThread::UI, base::NotFatalUntil::M162);
}
'''
SHELL_COMMON_FIXTURE = '''#include "build/build_config.h"
void OpenItem() {
  CHECK_CURRENTLY_ON(BrowserThread::UI, base::NotFatalUntil::M162);
}
'''
CRASH_FIXTURE = '''void ChromeCrashReporterClient::InitializeCrashReportingForProcess() {
  static ChromeCrashReporterClient* instance = nullptr;
  crash_reporter::SetCrashReporterClient(instance);
  std::ignore = crash_reporter::InitializeCrashpadWithEmbeddedHandler(
}
std::wstring ChromeCrashReporterClient::GetWerRuntimeExceptionModule() {
'''
UDP_FIXTURE = '''#include "build/build_config.h"
void P2PSocketUdp::Init() {
  DCHECK(!socket_);
  DCHECK((min_port == 0 && max_port == 0) || min_port > 0);
}
'''
FILE_URL_FIXTURE = '''void FileURLLoaderFactory::CreateLoaderAndStartInternal(
    const network::ResourceRequest request,
    network::mojom::FetchResponseType response_type,
    mojo::PendingReceiver<network::mojom::URLLoader> loader,
    mojo::PendingRemote<network::mojom::URLLoaderClient> client) {
  DCHECK_CALLED_ON_VALID_THREAD(thread_checker_);
  net::FileURLToFilePath(request.url, &file_path);
  file_access::ScopedFileAccessDelegate::Get();
  base::GetFileInfo(file_path, &info);
}
void CreateFileURLLoaderBypassingSecurityChecks(
    const network::ResourceRequest& request,
    mojo::PendingReceiver<network::mojom::URLLoader> loader,
    mojo::PendingRemote<network::mojom::URLLoaderClient> client,
    std::unique_ptr<FileURLLoaderObserver> observer,
    bool allow_directory_listing,
    scoped_refptr<net::HttpResponseHeaders> extra_response_headers) {
  base::FilePath path;
  net::FileURLToFilePath(request.url, &path);
  file_access::ScopedFileAccessDelegate::RequestFilesAccessForSystemIO({path}, callback);
}
'''


def fake_formatter(directory):
    script = Path(directory) / "fake-format"
    script.write_text("#!/bin/sh\ncat\necho '// formatted'\n")
    script.chmod(0o755)
    return script


class LayerInventoryTests(unittest.TestCase):
    def test_only_the_browser_mode_source_is_shared_with_the_spawn_layer(self):
        self.assertEqual(set(product_layers.paths(MAC)) & SPAWN_PATHS,
                         {"chrome/common/cm_browser_mode.cc", "chrome/app/chrome_main_delegate.cc"})
        self.assertEqual([r.__name__ for r in macos_spawn_patch.RECIPES],
                         ["macos_spawn_changes", "macos_spawn_sandbox", "macos_spawn_bootstrap",
                          "ui_frame_diagnostics"])
        self.assertTrue(all("_mac" in path or path.startswith("sandbox/mac/")
                            for path in macos_spawn_patch.ADDITIONS))

    def test_platforms_share_every_product_layer_and_differ_only_in_their_own(self):
        shared = product_layers.SHARED_RECIPES
        self.assertEqual(product_layers.recipes(MAC),
                         shared + product_layers.CONTROL_RECIPES + (product_layers.profile_crypto,))
        self.assertEqual(product_layers.recipes(WIN),
                         shared + (windows_geolocation, windows_regional, windows_p2p,
                                   windows_mdns, windows_control, windows_shell, windows_crash,
                                   windows_host_state, windows_direct_network, windows_launch,
                                   windows_policy, windows_webauthn, windows_notifications,
                                   windows_integration, windows_import, product_layers.windows_fonts,
                                   windows_elevation)
                         + product_layers.CONTROL_RECIPES + (product_layers.windows_profile_crypto,))
        self.assertEqual(shared[0], control_session)
        mac, windows = set(product_layers.paths(MAC)), set(product_layers.paths(WIN))
        crypto = product_layers.windows_profile_crypto
        fonts = product_layers.windows_fonts
        self.assertEqual(windows - mac,
                         (WINDOWS_PATHS | set(fonts.PATHS) | set(fonts.ADDITIONS)
                          | set(crypto.PATHS) | set(crypto.ADDITIONS)) - mac)
        self.assertEqual(mac - windows, crypto.MAC_ONLY | set(crypto.EXCLUDED))
        self.assertFalse(set(ui_frame_diagnostics.PATHS) & mac)
        self.assertNotIn(windows_regional.PATH, mac)
        with self.assertRaises(ValueError):
            product_layers.recipes("linux-x64")

    def test_no_spawn_or_sandbox_edit_reaches_the_product_layer(self):
        for platform in (MAC, WIN):
            paths = product_layers.paths(platform)
            spawn_paths = {path for path in paths if path.startswith(("base/process/", "sandbox/"))}
            self.assertEqual(spawn_paths, {windows_launch.LAUNCH} if platform == WIN else set())
            for path in ("chrome/browser/process_singleton_posix.cc",
                         "content/browser/child_process_launcher_helper_mac.cc",
                         "chrome/browser/platform_util_mac.mm"):
                self.assertNotIn(path, paths)
        # Only the Windows layer refuses shell launches; macOS keeps its spawn-layer edit.
        self.assertNotIn("chrome/browser/platform_util.cc", product_layers.paths(MAC))
        self.assertEqual(set(windows_shell.PATHS) & set(product_layers.paths(MAC)), set())

    def test_bootstrap_inputs_are_formatted_but_not_edited_twice(self):
        for path in control_session.FORMATTED_INPUTS:
            self.assertEqual(control_session.apply(path, "unchanged\n"), "unchanged\n")
        with self.assertRaises(ValueError):
            control_session.apply("chrome/browser/unknown.cc", "")


class WindowsRecipeTests(unittest.TestCase):
    def test_geolocation_short_circuits_every_os_permission_entry(self):
        result = windows_geolocation.apply(windows_geolocation.PATH, GEOLOCATION_FIXTURE)
        self.assertEqual(result.count("cm_browser::IsManaged()"), 5)
        self.assertIn('#include "chrome/common/cm_browser_mode.h"', result)
        request = result[result.index("  void Request("):]
        self.assertIn("PostTask(\n          FROM_HERE, std::move(callback));\n      return;", request)
        with self.assertRaises(ValueError):
            windows_geolocation.apply(windows_geolocation.PATH, result)
        with self.assertRaises(ValueError):
            windows_geolocation.apply(windows_geolocation.PATH,
                                      GEOLOCATION_FIXTURE.replace("IsDenied", "IsBlocked"))

    def test_locale_fallback_stays_inside_the_windows_resolver(self):
        result = windows_regional.apply(windows_regional.PATH, LOCALE_FIXTURE)
        guard = result.index("#if BUILDFLAG(IS_WIN)")
        self.assertLess(guard, result.index(windows_regional.ANCHOR))
        self.assertIn('GetSwitchValueASCII("lang").empty()', result)
        self.assertIn('"en-US"', result)
        with self.assertRaises(ValueError):
            windows_regional.apply(windows_regional.PATH, result)
        moved = windows_regional.ANCHOR + "\n" + LOCALE_FIXTURE.replace(windows_regional.ANCHOR, "")
        with self.assertRaises(ValueError):
            windows_regional.apply(windows_regional.PATH, moved)

    def test_form_text_never_uses_the_hosts_region(self):
        forms = windows_regional.apply(windows_regional.FORMS, '''#include "base/check_op.h"
  if (DeprecatedEqualIgnoringCase(locale_language_code,
                                  user_default_language_code))
  bool defaults_for_locale = WebTestSupport::IsRunningWebTest();
''')
        self.assertEqual(forms.count('HasSwitch("cm-browser-timezone")'), 2)
        proxy = windows_regional.apply(windows_regional.PROXY, '''#include "base/containers/span.h"
  if (base::EqualsCaseInsensitiveASCII(locale_language_code,
                                       default_language_code)) {
''')
        self.assertIn('HasSwitch("cm-browser-account-geolocation") &&', proxy)
        for path, text in ((windows_regional.FORMS, forms), (windows_regional.PROXY, proxy)):
            with self.assertRaises(ValueError):
                windows_regional.apply(path, text)

    def test_webrtc_udp_is_denied_only_for_a_managed_windows_service(self):
        header = windows_p2p.apply(windows_p2p.SERVICE_H, SERVICE_H_FIXTURE)
        service = windows_p2p.apply(windows_p2p.SERVICE, SERVICE_FIXTURE)
        udp = windows_p2p.apply(windows_p2p.UDP, UDP_FIXTURE)
        self.assertIn("#if BUILDFLAG(IS_WIN)\n  static bool IsCmBrowserManagedProcess();", header)
        self.assertLess(service.index("g_cm_browser_managed_process.store(true)"),
                        service.index("bool NetworkService::IsCmBrowserManagedProcess()"))
        self.assertIn("#include <atomic>", service)
        init = udp[udp.index("void P2PSocketUdp::Init()"):]
        self.assertLess(init.index("IsCmBrowserManagedProcess()"), init.index("DCHECK(!socket_);"))
        self.assertIn("OnError();\n    return;", init)
        for path, text in ((windows_p2p.SERVICE_H, header), (windows_p2p.SERVICE, service),
                           (windows_p2p.UDP, udp)):
            with self.assertRaises(ValueError):
                windows_p2p.apply(path, text)
        with self.assertRaises(ValueError):
            windows_p2p.apply(windows_p2p.UDP, UDP_FIXTURE.replace("DCHECK(!socket_);", ""))


class WindowsLaunchAndControlTests(unittest.TestCase):
    def test_ready_frame_is_written_on_windows_and_macos_text_is_kept(self):
        ipc = control_session.apply(windows_control.IPC,
                                    (HERE / "bootstrap/cm_browser_ipc.cc").read_text())
        control = control_session.apply(windows_control.CONTROL,
                                        (HERE / "bootstrap/cm_browser_control.cc").read_text())
        windows_ipc = windows_control.apply(windows_control.IPC, ipc)
        windows_control_text = windows_control.apply(windows_control.CONTROL, control)
        writer = windows_ipc[windows_ipc.index("bool WriteControlFrame("):
                             windows_ipc.index("std::optional<std::string> ReadControlFrame(")]
        self.assertEqual(writer.count("#if BUILDFLAG(IS_MAC)"), 1)
        self.assertLess(writer.index("#elif BUILDFLAG(IS_WIN)"), writer.index("WriteFile("))
        self.assertIn("CancelIoEx(pipe, &operation);", writer)
        self.assertIn("body.size() > 65536", writer[writer.index("#elif BUILDFLAG(IS_WIN)"):])
        self.assertIn(ipc[ipc.index("bool WriteControlFrame("):ipc.index("#else\n  return false;")],
                      writer)
        ready = windows_control_text[windows_control_text.index("  void Ready() {"):]
        self.assertIn('R"({"v":1,"event":"ready","spawn_broker":1})"', ready)
        self.assertIn('R"({"v":1,"event":"ready"})"', ready)
        self.assertLess(ready.index("#if BUILDFLAG(IS_MAC) || BUILDFLAG(IS_WIN)"),
                        ready.index("WriteControlFrame(control_, kReady"))
        with self.assertRaises(ValueError):
            windows_control.apply(windows_control.IPC, windows_ipc)
        with self.assertRaises(ValueError):
            windows_control.apply(windows_control.CONTROL, windows_control_text)
        test = windows_control.apply(windows_control.TEST,
                                     (HERE / "bootstrap/cm_browser_debug_pipe_test.cc").read_text())
        self.assertIn("WritesFramesOnTheOverlappedControlPipe", test)
        self.assertLess(test.index("WritesFramesOnTheOverlappedControlPipe"), test.rindex("#endif"))

    def test_shell_launches_are_refused_only_when_managed(self):
        result = windows_shell.apply(windows_shell.WIN, SHELL_WIN_FIXTURE)
        self.assertEqual(result.count("if (cm_browser::IsManaged()) {\n    return;\n  }"), 4)
        self.assertIn('#include "chrome/common/cm_browser_mode.h"', result)
        common = windows_shell.apply(windows_shell.COMMON, SHELL_COMMON_FIXTURE)
        self.assertIn("#if BUILDFLAG(IS_WIN)\n  if (cm_browser::IsManaged()) {", common)
        self.assertIn("OPEN_FAILED_FILE_ERROR", common)
        for path, text in ((windows_shell.WIN, result), (windows_shell.COMMON, common)):
            with self.assertRaises(ValueError):
                windows_shell.apply(path, text)
        with self.assertRaises(ValueError):
            windows_shell.apply(windows_shell.WIN, SHELL_WIN_FIXTURE.replace("OpenExternal", "Open"))

    def test_managed_browser_starts_no_crash_handler(self):
        result = windows_crash.apply(windows_crash.PATH, CRASH_FIXTURE)
        guard = result.index('L"cm-browser-control-handle"')
        self.assertLess(guard, result.index("static ChromeCrashReporterClient* instance"))
        self.assertLess(guard, result.index("InitializeCrashpadWithEmbeddedHandler"))
        self.assertIn('SetEnvironmentVariableW(L"CHROME_CRASHPAD_PIPE_NAME", nullptr)', result)
        self.assertEqual(result.count('L"cm-browser-account-geolocation"'), 2)
        self.assertIn("return std::wstring();", result)
        with self.assertRaises(ValueError):
            windows_crash.apply(windows_crash.PATH, result)

    def test_error_mode_never_clears_the_inherited_silent_crash_flag(self):
        fixture = '''void SuppressWindowsErrorDialogs() {
  UINT new_flags = SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX;
  UINT existing_flags = SetErrorMode(new_flags);
  SetErrorMode(existing_flags | new_flags);
}
'''
        result = windows_crash.apply(windows_crash.DELEGATE, fixture)
        self.assertIn("new_flags |= SEM_NOGPFAULTERRORBOX", result)
        self.assertIn("UINT existing_flags = GetErrorMode();", result)
        self.assertEqual(result.count("SetErrorMode("), 1)
        with self.assertRaises(ValueError):
            windows_crash.apply(windows_crash.DELEGATE, result)


class WindowsIsolationTests(unittest.TestCase):
    def apply_all(self, recipe, fixtures):
        results = {}
        for path, text in fixtures.items():
            results[path] = recipe.apply(path, text)
            with self.assertRaises(ValueError):
                recipe.apply(path, results[path])
        return results

    def test_host_proxy_settings_are_never_read_when_managed_on_either_platform(self):
        proxy = managed_proxy
        result = self.apply_all(proxy, {proxy.FACTORY: """#include "net/proxy_resolution/proxy_config_service.h"
  base_service = net::ProxyConfigService::CreateSystemProxyConfigService(
"""})[proxy.FACTORY]
        guard = result.index("if (cm_browser::IsManaged())")
        managed = result[guard:result.index("CreateSystemProxyConfigService")]
        self.assertIn("net::ProxyConfigWithAnnotation::CreateDirect()", managed)
        self.assertIn("return tracker->CreateTrackingProxyConfigService(", managed)
        self.assertNotIn("BUILDFLAG", result)
        self.assertNotIn(proxy.FACTORY, windows_host_state.PATHS)
        for platform in (MAC, WIN):
            self.assertIn(proxy, product_layers.recipes(platform))

    def test_managed_network_service_resolves_every_request_direct(self):
        proxy = managed_proxy
        result = self.apply_all(proxy, {proxy.CONTEXT: proxy.CUSTOM_PROXY + """    builder.set_proxy_delegate(std::make_unique<NetworkServiceProxyDelegate>(
  }
""" + proxy.PROXY_CONFIG})[proxy.CONTEXT]
        managed = f"if (network_service_ && network_service_->cm_browser_managed()) {{"
        delegate = result[:result.index(proxy.CUSTOM_PROXY)]
        self.assertTrue(delegate.startswith("  " + managed))
        for field in ("initial_custom_proxy_config", "custom_proxy_config_client_receiver",
                      "custom_proxy_connection_observer_remote"):
            self.assertIn(f"params_->{field}.reset();", delegate)
        direct = result.index("net::ConfiguredProxyResolutionService::CreateDirect()")
        config = result[result.rindex(managed, 0, direct):direct]
        for field in ("initial_proxy_config", "proxy_config_client_receiver",
                      "proxy_config_poller_client"):
            self.assertIn(f"params_->{field}.reset();", config)
        mojo = result.index("ProxyConfigServiceMojo")
        self.assertLess(result.index("} else {", direct), mojo)
        self.assertEqual(result.count("ProxyConfigServiceMojo"), 1)
        self.assertTrue(result.endswith("proxy_config_poller_client)));\n  }\n"))

    def test_only_component_extensions_remain_when_managed(self):
        host = windows_host_state
        result = host.apply(host.EXTENSIONS, """#include "chrome/common/chrome_switches.h"
  TRACE_EVENT0("browser,startup",
               "ExternalProviderImpl::CreateExternalProviders");
  ExternalRegistryLoader;
""")
        block = result[result.index("if (cm_browser::IsManaged())"):result.index("ExternalRegistryLoader")]
        self.assertIn("ExternalComponentLoader", block)
        self.assertIn("return;", block)
        for host_source in ("ExternalPolicyLoader", "ExternalPrefLoader"):
            self.assertNotIn(host_source, block)

    def test_pages_cannot_query_installed_windows_apps(self):
        host = windows_host_state
        result = host.apply(host.INSTALLED_APPS, """#include "build/build_config.h"
  if (base::FeatureList::IsEnabled(features::kFilterInstalledAppsWinMatching)) {
""")
        self.assertIn('HasSwitch(\n          "cm-browser-account-geolocation") &&', result)
        self.assertIn('#include "base/command_line.h"', result)

    def test_network_outside_the_broker_is_closed(self):
        direct = windows_direct_network
        results = self.apply_all(direct, {
            direct.UPDATER: """#include "chrome/common/chrome_paths.h"
bool ChromeConfigurator::EnabledBackgroundDownloader() const {
  DCHECK_CALLED_ON_VALID_SEQUENCE(sequence_checker_);
  return true;
}
""",
            direct.AUTH: """#include "chrome/common/chrome_version.h"
  auth_dynamic_params->server_allowlist =
      local_state->GetString(prefs::kAuthServerAllowlist);
""",
            direct.FILES: FILE_URL_FIXTURE,
            direct.MEDIA_ROUTER: """#include "chrome/common/chrome_switches.h"
bool MediaRouterEnabled(content::BrowserContext* context) {
""",
            direct.SERVICE_DISCOVERY: """#include "chrome/browser/local_discovery/service_discovery_client_impl.h"
  void CreateSockets(std::vector<std::unique_ptr<net::DatagramServerSocket>>*
                         sockets) override {
""",
        })
        updater = results[direct.UPDATER]
        self.assertLess(updater.index("return false;"), updater.index("return true;"))
        auth = results[direct.AUTH]
        self.assertIn('scheme != "basic" && scheme != "digest"', auth)
        self.assertIn("patterns_allowed_to_use_all_schemes.clear()", auth)
        self.assertIn("patterns_allowed_to_use_all_schemes_for_proxies.clear()", auth)
        files = results[direct.FILES]
        self.assertEqual(files.count("ERR_ACCESS_DENIED"), 2)
        self.assertNotIn("file_path.IsNetwork()", files)
        self.assertNotIn("MatchesExtension", files)
        self.assertIn("return false;", results[direct.MEDIA_ROUTER])
        self.assertIn("return;", results[direct.SERVICE_DISCOVERY])

    def test_file_url_entries_refuse_before_path_permissions_or_filesystem_access(self):
        direct = windows_direct_network
        result = direct.apply(direct.FILES, FILE_URL_FIXTURE)
        entries = result.split("void ")[1:]
        self.assertEqual(len(entries), 2)
        for entry in entries:
            guard = entry.index("#if BUILDFLAG(IS_WIN)")
            denial = entry.index("ERR_ACCESS_DENIED")
            self.assertLess(guard, denial)
            self.assertLess(denial, entry.index("FileURLToFilePath"))
            self.assertLess(denial, entry.index("file_access::"))
            self.assertIn('HasSwitch(\n          "cm-browser-account-geolocation")', entry)
            self.assertIn("return;\n  }\n#endif", entry)
        self.assertEqual(result.replace(direct.FILE_REFUSAL, ""), FILE_URL_FIXTURE)

    def test_file_url_refusal_requires_both_unique_entry_points(self):
        direct = windows_direct_network
        for anchor in direct.FILE_ENTRY_POINTS:
            for replacement in ("", anchor + anchor):
                with self.subTest(anchor=anchor, missing=not replacement):
                    with self.assertRaises(ValueError):
                        direct.apply(direct.FILES, FILE_URL_FIXTURE.replace(anchor, replacement, 1))

    def test_other_programs_are_refused_when_managed(self):
        launch = windows_launch
        results = self.apply_all(launch, {
            launch.LAUNCH: """namespace {

bool GetAppOutputInternal(
  TRACE_EVENT0("base", "GetAppOutput");
  TRACE_EVENT0("base", "LaunchElevatedProcess");
  TRACE_EVENT0("base", "LaunchProcess");
""",
            launch.MESSAGING: """#include "chrome/browser/win/isolated_browser/isolated_browser_support.h"
base::FilePath LaunchContext::FindManifest(const std::string& host_name,
                                           bool allow_user_level_hosts,
                                           std::string& error_message) {
""",
            launch.DEFAULT_BROWSER: """#include "chrome/common/chrome_switches.h"
  if (!install_static::SupportsSetAsDefaultBrowser()) {
    return SET_DEFAULT_NOT_ALLOWED;
""",
            launch.SHARE: """#include "build/build_config.h"
  UMA_HISTOGRAM_ENUMERATION(kWebShareApiCountMetric, WebShareMethod::kShare);
""",
        })
        base = results[launch.LAUNCH]
        self.assertEqual(base.count("IsRefusedForManagedBrowser("), 4)
        self.assertLess(base.index("bool IsRefusedForManagedBrowser"), base.index("bool GetAppOutputInternal"))
        self.assertIn("--cm-browser-control-handle=", base)
        self.assertIn("--cm-browser-account-geolocation", base)
        self.assertNotIn("cm_browser::", base)
        self.assertIn("return base::FilePath();", results[launch.MESSAGING])
        self.assertIn("cm_browser::IsManaged() ||", results[launch.DEFAULT_BROWSER])
        self.assertIn("ShareError::PERMISSION_DENIED", results[launch.SHARE])

    def test_managed_network_service_opens_no_mdns_sockets(self):
        mdns = windows_mdns
        results = self.apply_all(mdns, {
            mdns.SERVICE: """#include "net/dns/host_resolver_proc.h"
NetworkService* g_network_service = nullptr;
  if (cm_browser_managed_) {
    ConfigureStubHostResolver(
""",
            mdns.CONTEXT: """#if BUILDFLAG(ENABLE_MDNS)
  if (!mdns_responder_manager_) {
""",
        })
        service = results[mdns.SERVICE]
        self.assertLess(service.index("class CmNoMdnsSockets"), service.index("SetMdnsSocketFactoryForTesting"))
        self.assertLess(service.index("SetMdnsSocketFactoryForTesting"), service.index("ConfigureStubHostResolver"))
        context = results[mdns.CONTEXT]
        self.assertLess(context.index("IsCmBrowserManagedProcess()"), context.index("mdns_responder_manager_"))


class RenderTests(unittest.TestCase):
    def test_windows_eof_whitespace_survives_strict_forward_and_reverse_checks(self):
        recipe = SimpleNamespace(PATHS=("main_win.cc",),
                                 PRESERVE_TRAILING_NEWLINES=("main_win.cc",),
                                 apply=lambda path, text: text.replace("before", "after"))
        with tempfile.TemporaryDirectory() as name:
            root = Path(name)
            tool = root / "format-eof"
            tool.write_text("#!/usr/bin/python3\nimport sys\n"
                            "sys.stdout.write(sys.stdin.read().rstrip('\\n') + '\\n')\n")
            tool.chmod(0o755)
            before = {"main_win.cc": "int before;\nint tail;\n\n"}
            after = recipe_patch.render({}, (recipe,), before, root, tool)
            self.assertTrue(after["main_win.cc"].endswith("int tail;\n\n"))
            payload, _ = recipe_patch.make_patch(before, after)
            (root / "main_win.cc").write_text(before["main_win.cc"])
            (root / "change.patch").write_text(payload)
            for flags in ([], ["--reverse"]):
                subprocess.run(["git", "apply", *flags, "--whitespace=error", "change.patch"],
                               cwd=root, check=True, capture_output=True)
            self.assertEqual((root / "main_win.cc").read_text(), before["main_win.cc"])

    def test_new_cpp_source_has_one_eof_newline_after_formatting(self):
        with tempfile.TemporaryDirectory() as name:
            root = Path(name)
            tool = root / "format-eof"
            tool.write_text("#!/usr/bin/python3\nimport sys\n"
                            "sys.stdout.write(sys.stdin.read().rstrip('\\n') + '\\n\\n')\n")
            tool.chmod(0o755)
            result = recipe_patch.render({"new.cc": "int added;\n"}, (), {}, root, tool)
            self.assertEqual(result["new.cc"], "int added;\n")
            payload, _ = recipe_patch.make_patch({}, result)
            (root / "change.patch").write_text(payload)
            subprocess.run(["git", "apply", "--whitespace=error", "change.patch"],
                           cwd=root, check=True, capture_output=True)
            self.assertEqual((root / "new.cc").read_text(), result["new.cc"])

    def test_recipes_run_in_order_and_only_cpp_sources_are_formatted(self):
        first = SimpleNamespace(PATHS=("a.cc", "b.gn"), apply=lambda path, text: text + "first\n")
        second = SimpleNamespace(PATHS=("a.cc",), apply=lambda path, text: text + "second\n")
        with tempfile.TemporaryDirectory() as name:
            tool = fake_formatter(name)
            result = recipe_patch.render({"new.h": "added\n"}, (first, second),
                                         {"a.cc": "base\n", "b.gn": "gn\n"}, name, tool)
        self.assertEqual(result["a.cc"], "base\nfirst\nsecond\n// formatted\n")
        self.assertEqual(result["b.gn"], "gn\nfirst\n")
        self.assertEqual(result["new.h"], "added\n// formatted\n")

    def test_patch_applies_cleanly_and_reproduces_the_rendered_files(self):
        before = {"chrome/a.cc": "one\ntwo\n", "chrome/new.h": None}
        after = {"chrome/a.cc": "one\nthree\n", "chrome/new.h": "new\n"}
        payload, records = recipe_patch.make_patch(before, after)
        self.assertEqual([r["path"] for r in records], ["chrome/a.cc", "chrome/new.h"])
        self.assertIsNone(records[1]["before_sha256"])
        with tempfile.TemporaryDirectory() as name:
            root = Path(name)
            (root / "chrome").mkdir()
            (root / "chrome/a.cc").write_text(before["chrome/a.cc"])
            recipe_patch.write_new_text(root / "change.patch", payload)
            subprocess.run(["git", "apply", "--whitespace=error", "change.patch"], cwd=root,
                           check=True, capture_output=True)
            self.assertEqual({p: (root / p).read_text() for p in after}, after)
        self.assertEqual(recipe_patch.make_patch(after, after), ("", []))

    def test_missing_pinned_formatter_is_rejected(self):
        with tempfile.TemporaryDirectory() as name:
            with self.assertRaises(ValueError):
                recipe_patch.formatter(name)


class DriverStateTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        root = Path(self.directory.name).resolve()
        self.target = SimpleNamespace(platform=WIN, source=root / "src", state=root / "native-build")
        self.target.source.mkdir()
        self.target.state.mkdir()

    def tearDown(self):
        self.directory.cleanup()

    def write(self, path, text):
        destination = self.target.source / path
        destination.parent.mkdir(parents=True, exist_ok=True)
        destination.write_text(text)

    def test_group_created_additions_are_adopted_only_when_identical(self):
        self.write("chrome/a.cc", "original\n")
        self.write("chrome/new.h", "raw recipe source\n")
        originals = product_patch.fresh_originals(
            self.target, ["chrome/a.cc", "chrome/new.h"], {"chrome/new.h": "raw recipe source\n"})
        self.assertEqual(originals, {"chrome/a.cc": "original\n"})
        with self.assertRaises(ValueError):
            product_patch.fresh_originals(self.target, ["chrome/new.h"],
                                          {"chrome/new.h": "different\n"})

    def test_an_earlier_combined_spawn_state_is_refused(self):
        (self.target.state / product_patch.SPAWN_STATE_NAME).write_text("{}")
        with self.assertRaises(ValueError):
            product_patch.fresh_originals(self.target, [], {})

    def test_reapplication_skips_unchanged_outputs_and_protects_later_layers(self):
        digest = lambda text: recipe_patch.digest(text.encode())
        self.write("chrome/a.cc", "mine\n")
        self.write("chrome/mode.cc", "mine plus a later layer\n")
        state = {"outputs": {"chrome/a.cc": digest("mine\n"), "chrome/mode.cc": digest("mine\n")}}
        unchanged = {"chrome/a.cc": "mine\n", "chrome/mode.cc": "mine\n"}
        self.assertEqual(product_patch.pending(self.target, state, unchanged), {})
        changed = {"chrome/a.cc": "updated\n", "chrome/mode.cc": "mine\n"}
        self.assertEqual(product_patch.pending(self.target, state, changed),
                         {"chrome/a.cc": "updated\n"})
        with self.assertRaises(ValueError):
            product_patch.pending(self.target, state, {"chrome/a.cc": "mine\n",
                                                       "chrome/mode.cc": "updated\n"})
        with self.assertRaises(ValueError):
            product_patch.pending(self.target, state, {"chrome/a.cc": "mine\n"})

    def test_state_records_baseline_and_outputs(self):
        baseline = self.target.state / "run/original"
        self.target.source = self.target.source.resolve()
        product_patch.save_state(self.target, baseline, {"chrome/a.cc": "base\n"},
                                 {"chrome/a.cc": "out\n"})
        state = product_patch.load_state(self.target)
        self.assertEqual(state["outputs"], {"chrome/a.cc": recipe_patch.digest(b"out\n")})
        self.assertEqual((baseline / "chrome/a.cc").read_text(), "base\n")
        self.assertTrue(product_patch.applied(self.target))
        self.target.platform = MAC
        with self.assertRaises(ValueError):
            product_patch.load_state(self.target)


class PlatformLayoutTests(unittest.TestCase):
    def test_windows_uses_its_own_tools_and_production_arguments(self):
        target = platforms.layout(WIN)
        self.assertEqual(target.work.name, WIN)
        self.assertEqual(target.gn.relative_to(target.source).as_posix(), "buildtools/win/gn.exe")
        self.assertEqual(target.ninja.name, "ninja.exe")
        self.assertEqual(target.python.name, "python3.exe")
        self.assertEqual(target.executable("cm_browser_network_unittests").name,
                         "cm_browser_network_unittests.exe")
        self.assertNotIn("cm_spawn_broker_unittests", target.tests)
        arguments = platforms.build_args(WIN, production=True)
        for line in ('target_os = "win"', 'target_cpu = "x64"', "is_debug = false",
                     "is_component_build = true", "symbol_level = 0",
                     "cm_browser_gate_build = false"):
            self.assertIn(line + "\n", arguments)

    def test_macos_arguments_and_paths_are_unchanged(self):
        target = platforms.layout(MAC)
        self.assertEqual(target.source, apply_patches.SOURCE)
        self.assertEqual(target.gn.relative_to(target.source).as_posix(), "buildtools/mac/gn")
        self.assertIn("cm_spawn_broker_unittests", target.tests)
        self.assertTrue(platforms.build_args(MAC).startswith(
            'target_os = "mac"\ntarget_cpu = "arm64"\nis_debug = false\n'))

    def test_work_directory_must_be_a_simple_child_of_the_engine_root(self):
        self.assertEqual(platforms.layout(WIN, Path("w")).work.name, "w")
        for value in (Path("/tmp/elsewhere"), Path("a/b")):
            with self.assertRaises(Exception):
                platforms.layout(WIN, value)
        with self.assertRaises(ValueError):
            platforms.layout("linux-x64")

    def test_only_network_generation_omits_the_platform(self):
        target = platforms.layout(WIN)
        network = apply_patches.generation_command("network", target, Path("n.patch"))
        bootstrap = apply_patches.generation_command("bootstrap", target, Path("b.patch"))
        self.assertNotIn("--platform", network)
        self.assertEqual(bootstrap[-2:], ["--platform", WIN])


@unittest.skipUnless(os.environ.get("CM_PRODUCT_PATCH_SOURCE"),
                     "Set CM_PRODUCT_PATCH_SOURCE to a pristine pinned checkout")
class PinnedSourceTests(unittest.TestCase):
    def test_windows_recipes_match_the_pinned_upstream_sources(self):
        source = Path(os.environ["CM_PRODUCT_PATCH_SOURCE"])
        show = lambda path: subprocess.run(["git", "show", "HEAD:" + path], cwd=source,
                                           check=True, capture_output=True).stdout.decode()
        for recipe in (managed_proxy, windows_geolocation, windows_regional, windows_shell,
                       windows_crash, windows_host_state, windows_direct_network, windows_launch,
                       windows_policy, windows_webauthn, windows_notifications,
                       windows_integration, windows_import):
            for path in recipe.PATHS:
                recipe.apply(path, show(path))
        self.assertIn("OnError();", windows_p2p.apply(windows_p2p.UDP, show(windows_p2p.UDP)))

    def test_file_url_loader_construction_has_no_unreviewed_entry_point(self):
        source = Path(os.environ["CM_PRODUCT_PATCH_SOURCE"])
        text = subprocess.run(["git", "show", "HEAD:" + windows_direct_network.FILES], cwd=source,
                              check=True, capture_output=True).stdout.decode()
        self.assertEqual(len(re.findall(r"\bnew\s+FileURLLoader\b", text)), 1)
        self.assertEqual(len(re.findall(r"\bnew\s+FileURLDirectoryLoader\b", text)), 1)
        self.assertEqual(text.count("FileURLLoader::CreateAndStart"), 3)
        self.assertEqual(text.count("FileURLDirectoryLoader::CreateAndStart"), 2)
        self.assertEqual(text.count("CreateAndStart("), 4)
        self.assertEqual(text.count("file_url_loader->Start("), 2)


if __name__ == "__main__":
    unittest.main()
