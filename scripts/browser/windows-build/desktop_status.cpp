#include <windows.h>
#include <wtsapi32.h>

#include <cstdio>

int main() {
  DWORD own_session = 0;
  if (!ProcessIdToSessionId(GetCurrentProcessId(), &own_session))
    return static_cast<int>(GetLastError());
  const DWORD console = WTSGetActiveConsoleSessionId();
  LPWSTR buffer = nullptr;
  DWORD bytes = 0;
  if (!WTSQuerySessionInformationW(WTS_CURRENT_SERVER_HANDLE, console,
                                   WTSInfoEx, &buffer, &bytes)) {
    std::printf("{\"query_error\":%lu}\n", GetLastError());
    return 1;
  }
  if (bytes < sizeof(WTSINFOEXW)) {
    WTSFreeMemory(buffer);
    return 2;
  }
  const auto* info = reinterpret_cast<const WTSINFOEXW*>(buffer);
  const DWORD level = info->Level;
  const DWORD state = info->Data.WTSInfoExLevel1.SessionState;
  const LONG flags = info->Data.WTSInfoExLevel1.SessionFlags;
  WTSFreeMemory(buffer);
  if (level != 1)
    return 3;
  std::printf("{\"own_session\":%lu,\"console_session\":%lu,\"connect_state\":%lu,"
              "\"session_flags\":%ld,\"unlocked\":%s}\n", own_session, console,
              state, flags, flags == WTS_SESSIONSTATE_UNLOCK ? "true" : "false");
  return 0;
}
