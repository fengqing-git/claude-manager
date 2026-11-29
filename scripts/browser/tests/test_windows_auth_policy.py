"""Offline refusal contracts; these do not execute Windows or Chromium."""

import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from bootstrap import windows_policy as policy
from bootstrap import windows_webauthn as webauthn


POLICY_FIXTURES = {
    policy.CONNECTOR: '''#include "chrome/common/chrome_paths.h"
ChromeBrowserPolicyConnector::CreatePlatformProvider() {
#if BUILDFLAG(IS_WIN)
  auto loader = PolicyLoaderWin::Create();
#elif BUILDFLAG(IS_MAC)
  return MacPolicy();
#endif
}
''',
    policy.PROFILE_PATH: '''#include "base/strings/utf_string_conversions.h"
void CheckUserDataDirPolicy(base::FilePath* user_data_dir) {
  ReadRegistryInto(user_data_dir);
}
''',
    policy.INSTALL_PATH: '''#include "chrome/chrome_elf/nt_registry/nt_registry.h"
bool g_temp_user_data_dir_created_for_headless = false;
bool GetUserDataDirectoryImpl(const std::wstring& command_line,
                              const InstallConstants& mode,
                              std::wstring* result,
                              std::wstring* invalid_supplied_directory) {
  std::wstring user_data_dir =
      GetCommandLineSwitchValue(command_line, kUserDataDirSwitch);
  GetUserDataDirFromRegistryPolicyIfSet(mode, &user_data_dir);
  bool got_valid_directory =
      !user_data_dir.empty() && RecursiveDirectoryCreate(user_data_dir);
  if (!got_valid_directory) {
    *invalid_supplied_directory = user_data_dir;
    got_valid_directory = GetDefaultUserDataDirectory(mode, &user_data_dir);
  }
  *result = MakeAbsoluteFilePath(user_data_dir);
  return true;
}
''',
    policy.CLIENT: '''#include "chrome/common/cm_browser_mode.h"
void ChromeContentBrowserClient::AppendExtraCommandLineSwitches(
    base::CommandLine* command_line,
    int child_process_id) {
  AppendUpstreamSwitches(command_line);
}
''',
    policy.CLOUD: '''bool ChromeBrowserCloudManagementController::IsEnabled() {
#if BUILDFLAG(GOOGLE_CHROME_BRANDING)
  return true;
#else
  return HasCloudManagementSwitch();
#endif
}
''',
    policy.REPORTING: '''#include "build/branding_buildflags.h"
bool ReportingIsEnforcedByPolicy(bool* crash_reporting_enabled) {
  return ReadMetricsPolicy(crash_reporting_enabled);
}
''',
    policy.UPDATER: '''#include "base/enterprise_util.h"
bool UpdaterState::IsAutoupdateCheckEnabled() {
  return ReadHostUpdateEnabled();
}
int UpdaterState::GetUpdatePolicy() {
  return ReadHostUpdatePolicy();
}
''',
    policy.SITE_LIST: '''#include "base/files/file.h"
#include "build/branding_buildflags.h"
GURL BrowserSwitcherServiceWin::GetIeemSitelistUrl() {
  return ReadIeRegistrySiteList();
}
''',
}

AUTHENTICATOR_FIXTURE = '''#if BUILDFLAG(IS_WIN)
#include "base/strings/utf_string_conversions.h"
#endif
namespace {

const char kImmediateTimeoutWhileWaitingForUi[] = "timeout";
}
void AuthenticatorCommonImpl::MakeCredential(
    url::Origin caller_origin,
    blink::mojom::PublicKeyCredentialCreationOptionsPtr options,
    blink::mojom::PaymentOptionsPtr payment_options,
    MakeCredentialCallback callback) {
  DiscoverAuthenticatorAndShowUi();
}
void AuthenticatorCommonImpl::GetCredential(
    url::Origin caller_origin,
    blink::mojom::GetCredentialOptionsPtr options,
    blink::mojom::PaymentOptionsPtr payment_options,
    GetCredentialCallback callback) {
  if (!options->public_key) {
    GetPasswordOnlyCredential();
    return;
  }
  DiscoverAuthenticatorAndShowUi();
}
void AuthenticatorCommonImpl::GetClientCapabilities(
    url::Origin caller_origin,
    blink::mojom::Authenticator::GetClientCapabilitiesCallback callback) {
  QuerySystemCapabilities();
}
void AuthenticatorCommonImpl::IsUvpaaAvailableInternal(
    url::Origin caller_origin,
    blink::mojom::Authenticator::
        IsUserVerifyingPlatformAuthenticatorAvailableCallback callback,
    bool is_get_client_capabilities_call) {
  QueryWindowsHello();
}
void AuthenticatorCommonImpl::IsConditionalMediationAvailable(
    url::Origin caller_origin,
    blink::mojom::Authenticator::IsConditionalMediationAvailableCallback
        callback) {
  QueryConditionalSystemMediation();
}
void AuthenticatorCommonImpl::Report(
    url::Origin caller_origin,
    blink::mojom::PublicKeyCredentialReportOptionsPtr options,
    blink::mojom::Authenticator::ReportCallback callback) {
  UpdateSystemCredentials();
}
'''

NATIVE_FIXTURE = '''#include "base/compiler_specific.h"
#include "components/device_event_log/device_event_log.h"
namespace {
WinWebAuthnApi* g_api_override = nullptr;
}
WinWebAuthnApi* WinWebAuthnApi::GetDefault() {
  if (g_api_override) {
    return g_api_override;
  }
  static base::NoDestructor<WinWebAuthnApiImpl> api;
  return api.get();
}
'''

PROFILE_HARNESS = r'''#include <cstdlib>
#include <optional>
#include <string>
#define BUILDFLAG(flag) (flag)
struct InstallConstants {};
constexpr wchar_t kUserDataDirSwitch[] = L"user-data-dir";
constexpr unsigned ERROR_PATH_NOT_FOUND = 3;
bool valid_directory, valid_absolute, terminate_fails;
unsigned registry_reads, defaults;
std::wstring supplied_path = L"account-profile";
std::optional<bool> GetCommandLineSwitch(const std::wstring& line, const wchar_t* name) {
  return line.find(std::wstring(L"--") + name) != std::wstring::npos
             ? std::make_optional(true) : std::nullopt;
}
std::wstring GetCommandLineSwitchValue(const std::wstring&, const wchar_t*) {
  return supplied_path;
}
void GetUserDataDirFromRegistryPolicyIfSet(const InstallConstants&, std::wstring*) {
  ++registry_reads;
}
bool RecursiveDirectoryCreate(const std::wstring&) { return valid_directory; }
bool GetDefaultUserDataDirectory(const InstallConstants&, std::wstring* path) {
  ++defaults;
  *path = L"host-profile";
  return true;
}
std::wstring MakeAbsoluteFilePath(const std::wstring& path) {
  return valid_absolute ? path : L"";
}
unsigned GetCurrentProcess() { return 17; }
bool TerminateProcess(unsigned handle, unsigned code) {
  if (handle != 17) std::_Exit(99);
  if (terminate_fails) return false;
  std::_Exit(code);
}
[[noreturn]] void ExitProcess(unsigned code) { std::_Exit(code); }
'''

PROFILE_MAIN = r'''
int main(int argc, char** argv) {
  const std::string scenario = argv[1];
  valid_directory = scenario == "valid-main" || scenario == "valid-helper" ||
                    scenario == "bad-absolute";
  valid_absolute = scenario != "bad-absolute";
  terminate_fails = scenario == "terminate-failure";
  if (scenario == "empty-profile") supplied_path.clear();
  const bool managed = scenario != "unmanaged";
  const std::wstring command = !managed ? L"" :
      (scenario == "bad-helper" || scenario == "valid-helper"
        ? L"--cm-browser-account-geolocation" : L"--cm-browser-control-handle=42");
  std::wstring result, invalid;
  if (!GetUserDataDirectoryImpl(command, InstallConstants(), &result, &invalid)) return 90;
  if (!managed || !IS_WIN) {
    return registry_reads == 1 && defaults == !valid_directory &&
           result == (valid_directory ? L"account-profile" : L"host-profile") ? 0 : 91;
  }
  return valid_directory && valid_absolute && registry_reads == 0 && defaults == 0 &&
         result == L"account-profile" ? 0 : 92;
}
'''


class WindowsPolicyTests(unittest.TestCase):
    def test_early_profile_policy_cannot_replace_the_account_directory(self):
        early = policy.apply(policy.INSTALL_PATH, POLICY_FIXTURES[policy.INSTALL_PATH])
        self.assertLess(early.index(policy.CONTROL_SWITCH),
                        early.index("GetUserDataDirFromRegistryPolicyIfSet"))
        self.assertLess(early.index(policy.MANAGED_SWITCH),
                        early.index("GetUserDataDirFromRegistryPolicyIfSet"))
        self.assertIn("#else\n  GetUserDataDirFromRegistryPolicyIfSet", early)
        main = policy.apply(policy.PROFILE_PATH, POLICY_FIXTURES[policy.PROFILE_PATH])
        self.assertLess(main.index("    return;"), main.index("ReadRegistryInto"))

    def test_managed_directory_failure_exits_before_any_host_fallback(self):
        result = policy.apply(policy.INSTALL_PATH, POLICY_FIXTURES[policy.INSTALL_PATH])
        start = result.index("  if (!got_valid_directory && cm_browser_policy_isolation)")
        fallback = result.index("    got_valid_directory = GetDefaultUserDataDirectory")
        self.assertLess(start, fallback)
        self.assertIn(policy.EXIT_PROFILE + "();", result[start:fallback])
        self.assertIn("[[noreturn]] void " + policy.EXIT_PROFILE, result)
        self.assertLess(result.index("::TerminateProcess"), result.index("::ExitProcess"))
        self.assertNotIn("CHECK(", result)
        self.assertNotIn("RaiseException", result)
        self.assertIn('if (cm_browser_policy_isolation && user_data_dir.empty())', result)
        self.assertIn('if (cm_browser_policy_isolation && result->empty())', result)

    def test_profile_refuses_missing_or_duplicated_exit_anchors(self):
        source = POLICY_FIXTURES[policy.INSTALL_PATH]
        anchors = (
            "bool g_temp_user_data_dir_created_for_headless = false;\n",
            "  GetUserDataDirFromRegistryPolicyIfSet(mode, &user_data_dir);\n",
            "  bool got_valid_directory =\n"
            "      !user_data_dir.empty() && RecursiveDirectoryCreate(user_data_dir);\n",
            "  *result = MakeAbsoluteFilePath(user_data_dir);\n",
        )
        for anchor in anchors:
            for replacement in ("", anchor + anchor):
                with self.subTest(anchor=anchor, missing=not replacement):
                    with self.assertRaises(ValueError):
                        policy.apply(policy.INSTALL_PATH, source.replace(anchor, replacement, 1))

    @unittest.skipUnless(shutil.which("clang++"), "Host C++ contract compiler unavailable")
    def test_transformed_profile_code_keeps_host_profile_out_of_every_error_path(self):
        transformed = policy.apply(policy.INSTALL_PATH, POLICY_FIXTURES[policy.INSTALL_PATH])
        body = re.sub(r'^#include "[^"\n]+"\n', '', transformed, flags=re.MULTILINE)
        with tempfile.TemporaryDirectory(prefix="cm-profile-refusal-") as directory:
            source = Path(directory) / "profile.cc"
            source.write_text(PROFILE_HARNESS + body + PROFILE_MAIN)
            for windows in (1, 0):
                executable = Path(directory) / ("profile-" + str(windows))
                subprocess.run([shutil.which("clang++"), "-std=c++17", "-DIS_WIN=" + str(windows),
                                str(source), "-o", str(executable)], check=True,
                               capture_output=True, timeout=30)
                cases = {"bad-main": 3, "bad-helper": 3, "terminate-failure": 3,
                         "empty-profile": 3, "bad-absolute": 3,
                         "valid-main": 0, "valid-helper": 0, "unmanaged": 0}
                if not windows:
                    cases = {"bad-main": 0, "bad-helper": 0, "valid-main": 0, "unmanaged": 0}
                for scenario, expected in cases.items():
                    with self.subTest(windows=windows, scenario=scenario):
                        process = subprocess.run([str(executable), scenario], capture_output=True,
                                                 timeout=5)
                        self.assertEqual(process.returncode, expected, process.stderr.decode())

    def test_platform_loader_and_cloud_enrollment_are_refused_before_creation(self):
        connector = policy.apply(policy.CONNECTOR, POLICY_FIXTURES[policy.CONNECTOR])
        self.assertLess(connector.index("return nullptr;"), connector.index("PolicyLoaderWin"))
        self.assertIn("#elif BUILDFLAG(IS_MAC)\n  return MacPolicy();", connector)
        cloud = policy.apply(policy.CLOUD, POLICY_FIXTURES[policy.CLOUD])
        self.assertLess(cloud.index("return false;"), cloud.index("GOOGLE_CHROME_BRANDING"))

    def test_helpers_get_the_same_marker_without_changing_other_platforms(self):
        client = policy.apply(policy.CLIENT, POLICY_FIXTURES[policy.CLIENT])
        self.assertIn('#if BUILDFLAG(IS_WIN)\n  // cm_browser_policy_isolation\n'
                      '  if (cm_browser::IsManaged()) {', client)
        self.assertIn(f'command_line->AppendSwitch("{policy.MANAGED_SWITCH}");', client)
        self.assertLess(client.index("#endif"), client.index("AppendUpstreamSwitches"))

    def test_direct_policy_readers_keep_defaults_without_reading_the_registry(self):
        reporting = policy.apply(policy.REPORTING, POLICY_FIXTURES[policy.REPORTING])
        self.assertLess(reporting.index("return false;"), reporting.index("ReadMetricsPolicy"))
        updates = policy.apply(policy.UPDATER, POLICY_FIXTURES[policy.UPDATER])
        self.assertLess(updates.index("return true;"), updates.index("ReadHostUpdateEnabled"))
        self.assertLess(updates.index("return -1;"), updates.index("ReadHostUpdatePolicy"))
        sites = policy.apply(policy.SITE_LIST, POLICY_FIXTURES[policy.SITE_LIST])
        self.assertLess(sites.index("return GURL();"), sites.index("ReadIeRegistrySiteList"))

    def test_repeated_or_shifted_policy_input_is_refused(self):
        for path, before in POLICY_FIXTURES.items():
            with self.subTest(path=path):
                after = policy.apply(path, before)
                with self.assertRaises(ValueError):
                    policy.apply(path, after)
                with self.assertRaises(ValueError):
                    policy.apply(path, before + before)


class WindowsWebAuthnTests(unittest.TestCase):
    def test_public_key_requests_fail_before_discovery_while_passwords_stay(self):
        result = webauthn.apply(webauthn.AUTHENTICATOR, AUTHENTICATOR_FIXTURE)
        make = result[result.index("void AuthenticatorCommonImpl::MakeCredential"):
                      result.index("void AuthenticatorCommonImpl::GetCredential")]
        self.assertLess(make.index("NOT_IMPLEMENTED"), make.index("DiscoverAuthenticator"))
        get = result[result.index("void AuthenticatorCommonImpl::GetCredential"):
                     result.index("void AuthenticatorCommonImpl::GetClientCapabilities")]
        self.assertIn("IsCmBrowserWebAuthnDisabled() && options->public_key", get)
        self.assertIn('  if (!options->public_key) {\n'
                      '    GetPasswordOnlyCredential();\n    return;\n  }', get)
        self.assertLess(get.index("NOT_IMPLEMENTED"), get.index("GetPasswordOnlyCredential"))

    def test_queries_and_signal_requests_return_before_the_system(self):
        result = webauthn.apply(webauthn.AUTHENTICATOR, AUTHENTICATOR_FIXTURE)
        for query in ("QueryWindowsHello", "QueryConditionalSystemMediation"):
            previous = result[:result.index(query)]
            self.assertIn("std::move(callback).Run(false);\n    return;", previous)
        capabilities = result[result.index("void AuthenticatorCommonImpl::GetClientCapabilities"):
                              result.index("void AuthenticatorCommonImpl::IsUvpaaAvailableInternal")]
        self.assertLess(capabilities.index("MakeCapability(name, false)"),
                        capabilities.index("QuerySystemCapabilities"))
        report = result[result.index("void AuthenticatorCommonImpl::Report"):]
        self.assertLess(report.index("NOT_IMPLEMENTED"), report.index("UpdateSystemCredentials"))

    def test_passkey_management_gets_an_unavailable_api_without_loading_a_dll(self):
        result = webauthn.apply(webauthn.NATIVE_API, NATIVE_FIXTURE)
        native = result[result.index("class CmUnavailableWinWebAuthnApi"):
                        result.index("WinWebAuthnApi* g_api_override")]
        self.assertIn("bool IsAvailable() override { return false; }", native)
        self.assertIn("bool SupportsSilentDiscovery() const override { return false; }", native)
        self.assertIn("DeletePlatformCredential", native)
        self.assertNotIn("LoadLibrary", native)
        self.assertNotIn("EnsureBound", native)
        self.assertNotIn("GetProcAddress", native)
        default = result[result.index("WinWebAuthnApi* WinWebAuthnApi::GetDefault()") :]
        self.assertLess(default.index("return unavailable.get()"), default.index("g_api_override"))
        self.assertIn("#endif\n  if (g_api_override)", default)

    def test_only_windows_checks_the_private_managed_switch(self):
        self.assertTrue(webauthn.HELPER.startswith("#if BUILDFLAG(IS_WIN)\n"))
        self.assertTrue(webauthn.HELPER.endswith("#endif\n\n"))
        self.assertIn(policy.MANAGED_SWITCH, webauthn.HELPER)
        self.assertIn(policy.CONTROL_SWITCH, webauthn.HELPER)
        self.assertFalse(any(not path.endswith(".cc")
                             for path in policy.PATHS + webauthn.PATHS))

    def test_repeated_or_shifted_webauthn_input_is_refused(self):
        for path, before in ((webauthn.AUTHENTICATOR, AUTHENTICATOR_FIXTURE),
                             (webauthn.NATIVE_API, NATIVE_FIXTURE)):
            with self.subTest(path=path):
                after = webauthn.apply(path, before)
                with self.assertRaises(ValueError):
                    webauthn.apply(path, after)
                with self.assertRaises(ValueError):
                    webauthn.apply(path, before + before)


if __name__ == "__main__":
    unittest.main()
