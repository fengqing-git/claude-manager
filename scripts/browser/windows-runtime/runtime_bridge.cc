#include "launch.h"
#include "bridge_paths.h"

#include <dwmapi.h>

#include <array>
#include <algorithm>
#include <cwchar>
#include <filesystem>
#include <string>
#include <vector>

namespace {

HMODULE module = nullptr;

std::filesystem::path Root() {
  std::array<wchar_t, 32768> path{};
  const DWORD size = GetModuleFileNameW(module, path.data(), static_cast<DWORD>(path.size()));
  gate::Require(size > 0 && size < path.size(), "bridge_module");
  auto root = std::filesystem::path(path.data()).parent_path();
  const auto run = root.filename().wstring();
  gate::Require(root.parent_path() == L"D:\\cm-browser-runtime-gate" && run.size() == 32 &&
      std::all_of(run.begin(), run.end(), [](wchar_t c) {
        return (c >= L'0' && c <= L'9') || (c >= L'a' && c <= L'f');
      }), "bridge_root");
  return root;
}

void Ordinary(const std::filesystem::path& path) {
  for (auto current = path; !current.empty(); current = current.parent_path()) {
    const DWORD flags = GetFileAttributesW(current.c_str());
    gate::Check(flags != INVALID_FILE_ATTRIBUTES, "bridge_path");
    gate::Require(!(flags & FILE_ATTRIBUTE_REPARSE_POINT), "bridge_reparse");
    if (current == current.parent_path()) break;
  }
}

gate::Handle OwnedProcess(HANDLE job, DWORD pid) {
  gate::Require(job && pid, "inspect_arguments");
  gate::Handle process(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid));
  gate::Check(process.get() != nullptr, "inspect_open");
  BOOL member = FALSE;
  gate::Check(IsProcessInJob(process.get(), job, &member), "inspect_job");
  gate::Require(member != FALSE, "inspect_foreign_job");
  std::array<wchar_t, 32768> path{};
  DWORD size = static_cast<DWORD>(path.size());
  gate::Check(QueryFullProcessImageNameW(process.get(), 0, path.data(), &size), "inspect_image");
  const auto image = std::filesystem::path(path.data());
  const auto expected = Root() / L"core";
  gate::Require(image.parent_path() == expected, "inspect_foreign_image");
  Ordinary(image);
  return process;
}

template <typename Function>
DWORD Result(Function function) {
  try { function(); return ERROR_SUCCESS; }
  catch (const gate::Error& error) { return error.code ? error.code : ERROR_INVALID_DATA; }
  catch (...) { return ERROR_INVALID_DATA; }
}

}  // namespace

namespace gate {
std::filesystem::path BridgeRoot() { return Root(); }
void RequireOrdinaryPath(const std::filesystem::path& path) { Ordinary(path); }
}  // namespace gate

struct SandboxInfo {
  DWORD size;
  DWORD pid;
  DWORD restricted;
  DWORD app_container;
  DWORD integrity;
  DWORD elevated;
  DWORD win32k_disabled;
  DWORD active;
  ULONGLONG created;
};

struct WindowInfo {
  DWORD size;
  DWORD pid;
  DWORD visible_count;
  LONG width;
  LONG height;
};

extern "C" __declspec(dllexport) DWORD WINAPI GateSpawnCore(
    const wchar_t* path, const wchar_t* arguments, HANDLE* inherited, DWORD count,
    HANDLE null_handle, HANDLE log_handle, HANDLE* process, HANDLE* job, DWORD* pid) {
  return Result([&] {
    gate::Require(path && arguments && inherited && process && job && pid && count == 6,
                  "spawn_bridge_arguments");
    const auto executable = Root() / L"core/chrome.exe";
    gate::Require(std::filesystem::path(path) == executable && std::wcslen(arguments) < 32767,
                  "spawn_bridge_image");
    Ordinary(executable);
    gate::Child child;
    const gate::StandardIo standard{null_handle, null_handle, log_handle};
    gate::Spawn(executable, arguments, std::span<const HANDLE>(inherited, count), child, &standard);
    *process = child.process.release();
    *job = child.job.release();
    *pid = child.pid;
  });
}

extern "C" __declspec(dllexport) DWORD WINAPI GateInspectProcess(
    HANDLE job, DWORD pid, SandboxInfo* output) {
  return Result([&] {
    gate::Require(output && output->size == sizeof(SandboxInfo), "inspect_size");
    auto process = OwnedProcess(job, pid);
    HANDLE raw = nullptr;
    gate::Check(OpenProcessToken(process.get(), TOKEN_QUERY, &raw), "inspect_token");
    gate::Handle token(raw);
    SandboxInfo result{};
    result.size = sizeof(result);
    result.pid = pid;
    result.restricted = IsTokenRestricted(token.get()) != FALSE;
    DWORD returned = 0;
    gate::Check(GetTokenInformation(token.get(), TokenIsAppContainer, &result.app_container,
        sizeof(result.app_container), &returned), "inspect_app_container");
    TOKEN_ELEVATION elevation{};
    gate::Check(GetTokenInformation(token.get(), TokenElevation, &elevation,
        sizeof(elevation), &returned), "inspect_elevated");
    result.elevated = elevation.TokenIsElevated;
    DWORD size = 0;
    GetTokenInformation(token.get(), TokenIntegrityLevel, nullptr, 0, &size);
    gate::Require(size > 0 && size <= 65536, "integrity_size");
    std::vector<BYTE> data(size);
    gate::Check(GetTokenInformation(token.get(), TokenIntegrityLevel, data.data(), size, &size),
                "inspect_integrity");
    auto* label = reinterpret_cast<TOKEN_MANDATORY_LABEL*>(data.data());
    gate::Require(IsValidSid(label->Label.Sid) && *GetSidSubAuthorityCount(label->Label.Sid) > 0,
                  "integrity_sid");
    result.integrity = *GetSidSubAuthority(label->Label.Sid, *GetSidSubAuthorityCount(label->Label.Sid) - 1);
    PROCESS_MITIGATION_SYSTEM_CALL_DISABLE_POLICY policy{};
    gate::Check(GetProcessMitigationPolicy(process.get(), ProcessSystemCallDisablePolicy,
        &policy, sizeof(policy)), "inspect_win32k");
    result.win32k_disabled = policy.DisallowWin32kSystemCalls;
    DWORD code = 0;
    gate::Check(GetExitCodeProcess(process.get(), &code), "inspect_active");
    result.active = code == STILL_ACTIVE;
    FILETIME created{}, exited{}, kernel{}, user{};
    gate::Check(GetProcessTimes(process.get(), &created, &exited, &kernel, &user), "inspect_created");
    result.created = (static_cast<ULONGLONG>(created.dwHighDateTime) << 32) | created.dwLowDateTime;
    *output = result;
  });
}

extern "C" __declspec(dllexport) DWORD WINAPI GateInspectWindow(HANDLE job, DWORD pid, WindowInfo* output) {
  return Result([&] {
    gate::Require(output && output->size == sizeof(WindowInfo), "window_size");
    auto process = OwnedProcess(job, pid);
    WindowInfo result{sizeof(WindowInfo), pid, 0, 0, 0};
    EnumWindows([](HWND window, LPARAM parameter) -> BOOL {
      auto* information = reinterpret_cast<WindowInfo*>(parameter);
      DWORD owner = 0;
      GetWindowThreadProcessId(window, &owner);
      if (owner != information->pid || !IsWindowVisible(window) || IsIconic(window)) return TRUE;
      DWORD cloaked = 1;
      RECT rectangle{};
      if (FAILED(DwmGetWindowAttribute(window, DWMWA_CLOAKED, &cloaked, sizeof(cloaked))) ||
          cloaked || !GetWindowRect(window, &rectangle)) return TRUE;
      const LONG width = rectangle.right - rectangle.left;
      const LONG height = rectangle.bottom - rectangle.top;
      if (width > 100 && height > 100) {
        ++information->visible_count;
        information->width = width;
        information->height = height;
      }
      return TRUE;
    }, reinterpret_cast<LPARAM>(&result));
    *output = result;
  });
}

BOOL WINAPI DllMain(HINSTANCE instance, DWORD reason, LPVOID) {
  if (reason == DLL_PROCESS_ATTACH) module = instance;
  return TRUE;
}
