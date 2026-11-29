#include "context.h"

#include "handles.h"

#include <sddl.h>
#include <wtsapi32.h>

#include <algorithm>
#include <array>
#include <sstream>
#include <vector>

namespace gate {
namespace {

void OrdinaryPath(const std::filesystem::path& path) {
  for (auto current = path; !current.empty(); current = current.parent_path()) {
    const DWORD flags = GetFileAttributesW(current.c_str());
    Check(flags != INVALID_FILE_ATTRIBUTES, "path_attributes");
    Require(!(flags & FILE_ATTRIBUTE_REPARSE_POINT), "reparse_path");
    if (current == current.parent_path()) break;
  }
}

bool LowerHex(const std::wstring& value) {
  return value.size() == 32 && std::all_of(value.begin(), value.end(), [](wchar_t c) {
    return (c >= L'0' && c <= L'9') || (c >= L'a' && c <= L'f');
  });
}

std::wstring Sid(const std::string& text) {
  Require(text.size() < 256 && text.starts_with("S-1-") &&
      std::all_of(text.begin() + 2, text.end(), [](char c) { return (c >= '0' && c <= '9') || c == '-'; }),
      "sid_syntax");
  std::wstring wide(text.begin(), text.end());
  PSID sid = nullptr;
  Check(ConvertStringSidToSidW(wide.c_str(), &sid), "sid_parse");
  const bool valid = IsValidSid(sid) != FALSE;
  LocalFree(sid);
  Require(valid, "sid_value");
  return wide;
}

std::wstring ObjectName(HANDLE object) {
  std::array<wchar_t, 256> name{};
  DWORD needed = 0;
  Check(GetUserObjectInformationW(object, UOI_NAME, name.data(),
      static_cast<DWORD>(name.size() * sizeof(wchar_t)), &needed), "desktop_name");
  Require(needed > sizeof(wchar_t) && needed <= name.size() * sizeof(wchar_t), "desktop_name_size");
  return name.data();
}

}  // namespace

Context LoadContext() {
  std::array<wchar_t, 32768> executable{};
  const DWORD count = GetModuleFileNameW(nullptr, executable.data(), static_cast<DWORD>(executable.size()));
  Require(count > 0 && count < executable.size(), "module_path");
  Context context;
  context.executable = std::filesystem::path(executable.data());
  context.root = context.executable.parent_path();
  context.run = context.root.filename().wstring();
  Require(LowerHex(context.run) && context.root.parent_path() == L"D:\\cm-browser-runtime-gate",
          "owned_root");
  OrdinaryPath(context.executable);
  const auto path = context.root / L"gate-config.txt";
  OrdinaryPath(path);
  Handle file(CreateFileW(path.c_str(), GENERIC_READ, FILE_SHARE_READ, nullptr, OPEN_EXISTING,
                         FILE_FLAG_OPEN_REPARSE_POINT, nullptr));
  Check(file.get() != INVALID_HANDLE_VALUE, "config_open");
  LARGE_INTEGER size{};
  Check(GetFileSizeEx(file.get(), &size), "config_size");
  Require(size.QuadPart > 0 && size.QuadPart <= 1024, "config_bound");
  std::string content(static_cast<size_t>(size.QuadPart), '\0');
  DWORD read = 0;
  Check(ReadFile(file.get(), content.data(), static_cast<DWORD>(content.size()), &read, nullptr), "config_read");
  Require(read == content.size() && content.back() == '\n' && content.find('\r') == std::string::npos &&
      content.find('\0') == std::string::npos, "config_contents");
  std::istringstream stream(content);
  std::vector<std::string> fields;
  for (std::string field; std::getline(stream, field);) fields.push_back(field);
  Require(fields.size() == 5 && fields[0] == "CM_BROWSER_GUI_GATE_V1" &&
      std::wstring(fields[1].begin(), fields[1].end()) == context.run, "config_identity");
  context.console_sid = Sid(fields[2]);
  context.ssh_sid = Sid(fields[3]);
  Require(context.console_sid != context.ssh_sid, "separate_identities");
  Require(!fields[4].empty() && fields[4].size() < 5 &&
      std::all_of(fields[4].begin(), fields[4].end(), [](char c) { return c >= '0' && c <= '9'; }), "session_text");
  const unsigned long session = std::stoul(fields[4]);
  Require(session > 0 && std::to_string(session) == fields[4] && session < 65536, "session_value");
  context.session = session;
  OrdinaryPath(context.root / L"state");
  return context;
}

void RequireInteractive(const Context& context) {
  Require(CurrentSid() == context.console_sid, "console_identity");
  DWORD session = 0;
  Check(ProcessIdToSessionId(GetCurrentProcessId(), &session), "process_session");
  Require(session == context.session && session == WTSGetActiveConsoleSessionId(), "console_session");
  LPWSTR state = nullptr;
  DWORD bytes = 0;
  Check(WTSQuerySessionInformationW(WTS_CURRENT_SERVER_HANDLE, session, WTSConnectState, &state, &bytes),
        "console_state");
  const bool active = bytes == sizeof(WTS_CONNECTSTATE_CLASS) &&
      *reinterpret_cast<const WTS_CONNECTSTATE_CLASS*>(state) == WTSActive;
  WTSFreeMemory(state);
  Require(active, "console_active");
  Require(ObjectName(GetProcessWindowStation()) == L"WinSta0" &&
      ObjectName(GetThreadDesktop(GetCurrentThreadId())) == L"Default", "interactive_desktop");
  HDESK input = OpenInputDesktop(0, FALSE, DESKTOP_READOBJECTS);
  Check(input != nullptr, "input_desktop");
  struct Desktop { HDESK value; ~Desktop() { CloseDesktop(value); } } desktop{input};
  const bool unlocked = ObjectName(input) == L"Default";
  Require(unlocked, "console_unlocked");
  HANDLE raw = nullptr;
  Check(OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw), "elevation_token");
  Handle token(raw);
  TOKEN_ELEVATION elevation{};
  DWORD returned = 0;
  Check(GetTokenInformation(token.get(), TokenElevation, &elevation, sizeof(elevation), &returned), "elevation_query");
  Require(returned == sizeof(elevation) && elevation.TokenIsElevated == 0, "limited_token");
}

void WriteReport(const Context& context, const std::wstring& filename, const std::string& json) {
  Require(filename == L"gui-result.json" || filename == L"pipe-result.json", "report_name");
  const auto path = context.root / L"state" / filename;
  Handle file(CreateFileW(path.c_str(), GENERIC_WRITE, FILE_SHARE_READ, nullptr, CREATE_NEW,
                         FILE_ATTRIBUTE_NORMAL, nullptr));
  Check(file.get() != INVALID_HANDLE_VALUE, "report_open");
  DWORD written = 0;
  Check(WriteFile(file.get(), json.data(), static_cast<DWORD>(json.size()), &written, nullptr), "report_write");
  Require(written == json.size(), "report_size");
  Check(FlushFileBuffers(file.get()), "report_flush");
}

}  // namespace gate
