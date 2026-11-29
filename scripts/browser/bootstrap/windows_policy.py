"""Ignore host registry/GPO and cloud enrollment in a managed Windows browser.

The install-static path runs before Chromium's command-line singleton exists.
It uses the original control switch; helpers get the existing managed marker.
The normal connector never creates its platform loader or cloud enrollment.
"""

CONNECTOR = "chrome/browser/policy/chrome_browser_policy_connector.cc"
PROFILE_PATH = "chrome/browser/policy/policy_path_parser_win.cc"
INSTALL_PATH = "chrome/install_static/user_data_dir.cc"
CLIENT = "chrome/browser/chrome_content_browser_client.cc"
CLOUD = ("components/enterprise/browser/controller/"
         "chrome_browser_cloud_management_controller.cc")
REPORTING = "chrome/install_static/install_util.cc"
UPDATER = "chrome/browser/component_updater/updater_state_win.cc"
SITE_LIST = "chrome/browser/browser_switcher/browser_switcher_service_win.cc"
PATHS = (CONNECTOR, PROFILE_PATH, INSTALL_PATH, CLIENT, CLOUD,
         REPORTING, UPDATER, SITE_LIST)
MANAGED_SWITCH = "cm-browser-account-geolocation"
CONTROL_SWITCH = "cm-browser-control-handle"
EXIT_PROFILE = "ExitManagedBrowserWithInvalidProfile"
PROFILE_EXIT = f'''#if BUILDFLAG(IS_WIN)
[[noreturn]] void {EXIT_PROFILE}() {{
  // chrome_elf may hold the loader lock; skip DLL detach callbacks.
  ::TerminateProcess(::GetCurrentProcess(), ERROR_PATH_NOT_FOUND);
  ::ExitProcess(ERROR_PATH_NOT_FOUND);
}}
#endif
'''


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing or ambiguous Windows policy anchor")
    return source.replace(before, after, 1)


def process_guard(source, anchor, result):
    return once(source, anchor, anchor + "#if BUILDFLAG(IS_WIN)\n"
                "  // cm_browser_policy_isolation\n"
                '  const auto* command = base::CommandLine::ForCurrentProcess();\n'
                f'  if (command->HasSwitch("{CONTROL_SWITCH}") ||\n'
                f'      command->HasSwitch("{MANAGED_SWITCH}")) {{\n'
                f"    return {result};\n  }}\n#endif\n")


def apply(path, source):
    if path not in PATHS:
        raise ValueError("Unknown Windows policy source: " + path)
    if "cm_browser_policy_isolation" in source:
        raise ValueError("The Windows policy edit is already present")
    marker = "  // cm_browser_policy_isolation\n"
    if path == CONNECTOR:
        source = once(source, '#include "chrome/common/chrome_paths.h"',
                      '#include "chrome/common/chrome_paths.h"\n'
                      '#if BUILDFLAG(IS_WIN)\n'
                      '#include "chrome/common/cm_browser_mode.h"\n#endif')
        anchor = ("ChromeBrowserPolicyConnector::CreatePlatformProvider() {\n"
                  "#if BUILDFLAG(IS_WIN)\n")
        return once(source, anchor, anchor + marker +
                    "  if (cm_browser::IsManaged()) {\n"
                    "    return nullptr;\n  }\n")
    if path == PROFILE_PATH:
        source = once(source, '#include "base/strings/utf_string_conversions.h"',
                      '#include "base/command_line.h"\n'
                      '#include "base/strings/utf_string_conversions.h"\n'
                      '#include "build/build_config.h"')
        anchor = "void CheckUserDataDirPolicy(base::FilePath* user_data_dir) {\n"
        return once(source, anchor, anchor + "#if BUILDFLAG(IS_WIN)\n" + marker +
                    '  const auto* command = base::CommandLine::ForCurrentProcess();\n'
                    f'  if (command->HasSwitch("{CONTROL_SWITCH}") ||\n'
                    f'      command->HasSwitch("{MANAGED_SWITCH}")) {{\n'
                    "    return;\n  }\n#endif\n")
    if path == INSTALL_PATH:
        source = once(source, '#include "chrome/chrome_elf/nt_registry/nt_registry.h"',
                      '#include "build/build_config.h"\n'
                      '#include "chrome/chrome_elf/nt_registry/nt_registry.h"')
        anchor = "bool g_temp_user_data_dir_created_for_headless = false;\n"
        source = once(source, anchor, anchor + "\n" + PROFILE_EXIT)
        anchor = "  GetUserDataDirFromRegistryPolicyIfSet(mode, &user_data_dir);"
        source = once(source, anchor, "#if BUILDFLAG(IS_WIN)\n"
                    "  const bool cm_browser_policy_isolation =\n"
                    f'      GetCommandLineSwitch(command_line, L"{CONTROL_SWITCH}").has_value() ||\n'
                    f'      GetCommandLineSwitch(command_line, L"{MANAGED_SWITCH}").has_value();\n'
                    "  if (cm_browser_policy_isolation && user_data_dir.empty()) {\n"
                    f"    {EXIT_PROFILE}();\n  }}\n"
                    "  if (!cm_browser_policy_isolation) {\n"
                    "    GetUserDataDirFromRegistryPolicyIfSet(mode, &user_data_dir);\n"
                    "  }\n#else\n" + anchor + "\n#endif")
        anchor = ("  bool got_valid_directory =\n"
                  "      !user_data_dir.empty() && RecursiveDirectoryCreate(user_data_dir);\n")
        source = once(source, anchor, anchor + "#if BUILDFLAG(IS_WIN)\n"
                      "  if (!got_valid_directory && cm_browser_policy_isolation) {\n"
                      f"    {EXIT_PROFILE}();\n  }}\n#endif\n")
        anchor = "  *result = MakeAbsoluteFilePath(user_data_dir);\n"
        return once(source, anchor, anchor + "#if BUILDFLAG(IS_WIN)\n"
                    "  if (cm_browser_policy_isolation && result->empty()) {\n"
                    f"    {EXIT_PROFILE}();\n  }}\n#endif\n")
    if path == CLIENT:
        anchor = ("void ChromeContentBrowserClient::AppendExtraCommandLineSwitches(\n"
                  "    base::CommandLine* command_line,\n"
                  "    int child_process_id) {\n")
        return once(source, anchor, anchor + "#if BUILDFLAG(IS_WIN)\n" + marker +
                    "  if (cm_browser::IsManaged()) {\n"
                    f'    command_line->AppendSwitch("{MANAGED_SWITCH}");\n'
                    "  }\n#endif\n")
    if path == CLOUD:
        return process_guard(source,
                             "bool ChromeBrowserCloudManagementController::IsEnabled() {\n",
                             "false")
    if path == REPORTING:
        source = once(source, '#include "build/branding_buildflags.h"',
                      '#include "build/branding_buildflags.h"\n'
                      '#include "build/build_config.h"')
        anchor = "bool ReportingIsEnforcedByPolicy(bool* crash_reporting_enabled) {\n"
        return once(source, anchor, anchor + "#if BUILDFLAG(IS_WIN)\n" + marker +
                    f'  if (GetCommandLineSwitch(::GetCommandLine(), L"{CONTROL_SWITCH}").has_value() ||\n'
                    f'      GetCommandLineSwitch(::GetCommandLine(), L"{MANAGED_SWITCH}").has_value()) {{\n'
                    "    return false;\n  }\n#endif\n")
    if path == UPDATER:
        source = once(source, '#include "base/enterprise_util.h"',
                      '#include "base/command_line.h"\n'
                      '#include "base/enterprise_util.h"\n'
                      '#include "build/build_config.h"')
        source = process_guard(source, "bool UpdaterState::IsAutoupdateCheckEnabled() {\n",
                               "true")
        return process_guard(source, "int UpdaterState::GetUpdatePolicy() {\n", "-1")
    source = once(source, '#include "base/files/file.h"',
                  '#include "base/command_line.h"\n#include "base/files/file.h"')
    source = once(source, '#include "build/branding_buildflags.h"',
                  '#include "build/branding_buildflags.h"\n'
                  '#include "build/build_config.h"')
    return process_guard(source, "GURL BrowserSwitcherServiceWin::GetIeemSitelistUrl() {\n",
                         "GURL()")
