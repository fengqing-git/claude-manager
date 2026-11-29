"""Start no Crashpad handler for a managed Windows account browser.

macOS skips Crashpad in controlled mode. On Windows the handler would be another
chrome.exe (inside the WFP AppID rules), but its dumps could hold account page
memory and could be uploaded later, so a managed browser starts no handler,
database or upload. Its children find no handler pipe and also run without
Crashpad; clearing the inherited pipe variable keeps them off a foreign handler.
"""

PATH = "chrome/app/chrome_crash_reporter_client_win.cc"
DELEGATE = "chrome/app/chrome_main_delegate.cc"
PATHS = (PATH, DELEGATE)
MANAGED_SWITCH = "cm-browser-account-geolocation"


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing or ambiguous Windows crash reporting anchor")
    return source.replace(before, after, 1)


def apply(path, source):
    if path == PATH:
        if "cm-browser-control-handle" in source:
            raise ValueError("The Windows crash reporting edit is already present")
        anchor = "void ChromeCrashReporterClient::InitializeCrashReportingForProcess() {\n"
        source = once(source, anchor, anchor + f'''  // This runs in chrome_elf before the managed configuration is initialized.
  if (install_static::GetCommandLineSwitch(::GetCommandLine(),
                                            L"cm-browser-control-handle") ||
      install_static::GetCommandLineSwitch(::GetCommandLine(),
                                            L"{MANAGED_SWITCH}")) {{
    ::SetEnvironmentVariableW(L"CHROME_CRASHPAD_PIPE_NAME", nullptr);
    return;
  }}
''')
        anchor = "std::wstring ChromeCrashReporterClient::GetWerRuntimeExceptionModule() {\n"
        return once(source, anchor, anchor + f'''  if (install_static::GetCommandLineSwitch(::GetCommandLine(),
                                            L"cm-browser-control-handle") ||
      install_static::GetCommandLineSwitch(::GetCommandLine(),
                                            L"{MANAGED_SWITCH}")) {{
    return std::wstring();
  }}
''')
    if path == DELEGATE:
        anchor = "  UINT existing_flags = SetErrorMode(new_flags);\n"
        return once(source, anchor, '''  if (cm_browser::IsManaged()) {
    new_flags |= SEM_NOGPFAULTERRORBOX;
  }
  // Keep the inherited job flag set even during this update in child processes.
  UINT existing_flags = GetErrorMode();
''')
    raise ValueError("Unknown Windows crash reporting source: " + path)
