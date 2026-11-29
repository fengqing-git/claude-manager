"""Refuse other programs in a managed Windows browser, as macOS does through its broker.

WFP matches chrome.exe, so any other started program has the host's direct
network. base::LaunchProcess accepts only the browser's own executable; native
messaging hosts, the Windows Share UI and default-browser registration are refused
at their own entry points, because a broker-free Windows has no later check.
"""

LAUNCH = "base/process/launch_win.cc"
MESSAGING = "chrome/browser/extensions/api/messaging/launch_context_win.cc"
DEFAULT_BROWSER = "chrome/browser/shell_integration_win.cc"
SHARE = "chrome/browser/webshare/share_service_impl.cc"
PATHS = (LAUNCH, MESSAGING, DEFAULT_BROWSER, SHARE)
INCLUDE = '#include "chrome/common/cm_browser_mode.h"'

REFUSAL = r'''// A managed account browser may start only its own executable. The switch stays
// on the raw command line; helpers receive the existing managed-process marker.
bool IsRefusedForManagedBrowser(const FilePath& program) {
  const std::wstring command_line(::GetCommandLineW());
  if (command_line.find(L"--cm-browser-control-handle=") == std::wstring::npos &&
      command_line.find(L"--cm-browser-account-geolocation") == std::wstring::npos) {
    return false;
  }
  std::wstring self(32768, L'\0');
  const DWORD length = ::GetModuleFileNameW(nullptr, self.data(),
                                            static_cast<DWORD>(self.size()));
  if (length == 0 || length >= self.size()) {
    return true;
  }
  self.resize(length);
  return !FilePath::CompareEqualIgnoreCase(program.value(), self);
}

'''


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing or ambiguous Windows launch anchor")
    return source.replace(before, after, 1)


def apply(path, source):
    if "IsRefusedForManagedBrowser" in source or "cm_browser::" in source:
        raise ValueError("The Windows launch edits are already present")
    if path == LAUNCH:
        source = once(source, "namespace {\n\nbool GetAppOutputInternal(",
                      "namespace {\n\n" + REFUSAL + "bool GetAppOutputInternal(")
        anchor = '  TRACE_EVENT0("base", "GetAppOutput");\n'
        source = once(source, anchor, anchor +
                      "  if (IsRefusedForManagedBrowser(CommandLine::FromString(cl).GetProgram())) {\n"
                      "    return false;\n"
                      "  }\n")
        anchor = '  TRACE_EVENT0("base", "LaunchElevatedProcess");\n'
        source = once(source, anchor, anchor +
                      "  if (IsRefusedForManagedBrowser(cmdline.GetProgram())) {\n"
                      "    return Process();\n"
                      "  }\n")
        anchor = '  TRACE_EVENT0("base", "LaunchProcess");\n'
        return once(source, anchor, anchor +
                    "  if (IsRefusedForManagedBrowser(CommandLine::FromString(cmdline).GetProgram())) {\n"
                    "    ::SetLastError(ERROR_ACCESS_DENIED);\n"
                    "    return Process();\n"
                    "  }\n")
    if path == MESSAGING:
        source = once(source, '#include "chrome/browser/win/isolated_browser/isolated_browser_support.h"',
                      '#include "chrome/browser/win/isolated_browser/isolated_browser_support.h"\n' + INCLUDE)
        anchor = ("base::FilePath LaunchContext::FindManifest(const std::string& host_name,\n"
                  "                                           bool allow_user_level_hosts,\n"
                  "                                           std::string& error_message) {\n")
        return once(source, anchor, anchor + '''  // Native hosts run outside the browser's network rules; none exist here.
  if (cm_browser::IsManaged()) {
    return base::FilePath();
  }
''')
    if path == DEFAULT_BROWSER:
        source = once(source, '#include "chrome/common/chrome_switches.h"',
                      '#include "chrome/common/chrome_switches.h"\n' + INCLUDE)
        return once(source, "  if (!install_static::SupportsSetAsDefaultBrowser()) {\n"
                            "    return SET_DEFAULT_NOT_ALLOWED;",
                    "  if (cm_browser::IsManaged() ||\n"
                    "      !install_static::SupportsSetAsDefaultBrowser()) {\n"
                    "    return SET_DEFAULT_NOT_ALLOWED;")
    if path == SHARE:
        source = once(source, '#include "build/build_config.h"', '''#include "build/build_config.h"
#if BUILDFLAG(IS_WIN)
#include "chrome/common/cm_browser_mode.h"
#endif''')
        anchor = "  UMA_HISTOGRAM_ENUMERATION(kWebShareApiCountMetric, WebShareMethod::kShare);\n"
        return once(source, anchor, anchor + '''#if BUILDFLAG(IS_WIN)
  // The Share UI hands the page's data to other programs on the host's network.
  if (cm_browser::IsManaged()) {
    std::move(callback).Run(blink::mojom::ShareError::PERMISSION_DENIED);
    return;
  }
#endif
''')
    raise ValueError("Unknown Windows launch source: " + path)
