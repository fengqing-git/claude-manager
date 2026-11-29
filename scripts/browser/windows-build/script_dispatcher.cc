#include <windows.h>
#include <tlhelp32.h>

#include <array>
#include <cstdio>
#include <cwchar>
#include <filesystem>
#include <string>
#include <vector>

#include "dispatch_paths.h"
#include "script_dispatcher_config.h"

namespace {

struct Handle {
  HANDLE value = nullptr;
  ~Handle() { if (value && value != INVALID_HANDLE_VALUE) CloseHandle(value); }
};

int Fail(int code, const char* stage) {
  std::fprintf(stderr, "cm_gn_dispatcher stage=%s win32=%lu\n", stage, GetLastError());
  return code;
}

HANDLE ParentProcess() {
  Handle snapshot{CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)};
  if (snapshot.value == INVALID_HANDLE_VALUE) return nullptr;
  PROCESSENTRY32W entry = {};
  entry.dwSize = sizeof(entry);
  DWORD parent = 0;
  if (Process32FirstW(snapshot.value, &entry)) {
    do {
      if (entry.th32ProcessID == GetCurrentProcessId()) {
        parent = entry.th32ParentProcessID;
        break;
      }
    } while (Process32NextW(snapshot.value, &entry));
  }
  HANDLE process = OpenProcess(SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, FALSE, parent);
  FILETIME born, exited, kernel, user, own;
  if (!process || !GetProcessTimes(process, &born, &exited, &kernel, &user) ||
      !GetProcessTimes(GetCurrentProcess(), &own, &exited, &kernel, &user) ||
      CompareFileTime(&born, &own) > 0) {
    if (process) CloseHandle(process);
    return nullptr;
  }
  return process;
}

std::string Escape(std::wstring_view value) {
  int count = WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, value.data(),
      static_cast<int>(value.size()), nullptr, 0, nullptr, nullptr);
  if (count <= 0) return {};
  std::string result(count, '\0');
  if (!WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, value.data(),
      static_cast<int>(value.size()), result.data(), count, nullptr, nullptr)) return {};
  std::string escaped;
  for (unsigned char character : result) {
    if (character < 32) return {};
    if (character == '\\' || character == '"') escaped.push_back('\\');
    escaped.push_back(static_cast<char>(character));
  }
  return escaped;
}

bool Trace(std::wstring_view input, std::wstring_view canonical, int argc, bool setup,
           std::wstring_view before, std::wstring_view after) {
  const std::string line = "{\"argv1\":\"" + Escape(input) + "\",\"canonical_script\":\"" +
      Escape(canonical) + "\",\"argc\":" + std::to_string(argc) +
      ",\"mode\":" + (setup ? "1" : "0") +
      ",\"vs_before\":\"" + Escape(before) + "\",\"vs_after\":\"" + Escape(after) +
      "\",\"root_hash_kind\":\"sha256-utf8-canonical-path\",\"vs_before_sha256\":\"" +
      (setup ? cm_build::PathSha256(before) : "") + "\",\"vs_after_sha256\":\"" +
      (setup ? cm_build::PathSha256(after) : "") + "\"}\n";
  Handle file{CreateFileW(kTrace, FILE_APPEND_DATA, FILE_SHARE_READ | FILE_SHARE_WRITE,
      nullptr, OPEN_ALWAYS, FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT, nullptr)};
  BY_HANDLE_FILE_INFORMATION info = {};
  if (file.value == INVALID_HANDLE_VALUE || !GetFileInformationByHandle(file.value, &info) ||
      info.nNumberOfLinks != 1 || (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT)) return false;
  DWORD written = 0;
  return WriteFile(file.value, line.data(), static_cast<DWORD>(line.size()), &written, nullptr) &&
      written == line.size();
}

}  // namespace

int wmain(int argc, wchar_t** argv) {
  if (argc < 2) return 64;
  const std::wstring absolute = cm_build::AbsolutePath(argv[1]);
  if (!cm_build::IsWithin(absolute, kSource)) return 65;
  std::wstring script, interpreter;
  Handle script_file{cm_build::OpenCanonicalFile(absolute, &script)};
  Handle interpreter_file{cm_build::OpenCanonicalFile(kPython, &interpreter)};
  const bool setup = _wcsicmp(script.c_str(), kSetup) == 0;
  std::wstring before, combined;
  if (script.empty() || !cm_build::IsWithin(script, kSource) ||
      (_wcsicmp(std::filesystem::path(script).filename().c_str(), L"setup_toolchain.py") == 0 && !setup) ||
      (setup && !cm_build::HandleHasSha256(script_file.value, kSetupSha256)) ||
      interpreter != kPython) return 65;
  if (setup) {
    if (argc != 8 || std::wstring_view(argv[5]) != L"win" ||
        (std::wstring_view(argv[6]) != L"x86" && std::wstring_view(argv[6]) != L"x64") ||
        (std::wstring_view(argv[7]) != L"none" &&
         std::wstring(argv[7]) != L"environment." + std::wstring(argv[6]))) return 65;
    if (_wcsicmp(cm_build::AbsolutePath(argv[2]).c_str(), kInstalled) != 0 ||
        _wcsicmp(cm_build::AbsolutePath(argv[3]).c_str(), kSdk) != 0) return 65;
    before = cm_build::CanonicalDirectory(argv[2]);
    combined = cm_build::CanonicalDirectory(kCombined);
    const auto sdk = cm_build::CanonicalDirectory(argv[3]);
    if (_wcsicmp(before.c_str(), kInstalled) != 0 || _wcsicmp(combined.c_str(), kCombined) != 0 ||
        _wcsicmp(sdk.c_str(), kSdk) != 0 || cm_build::PathSha256(before).empty() ||
        cm_build::PathSha256(combined).empty()) return 65;
  }
  if (!Trace(argv[1], script, argc, setup, before, combined)) return 65;
  if (!SetEnvironmentVariableW(L"DEPOT_TOOLS_WIN_TOOLCHAIN", setup ? L"1" : L"0")) return 66;
  Handle parent{ParentProcess()};
  Handle job{CreateJobObjectW(nullptr, nullptr)};
  JOBOBJECT_EXTENDED_LIMIT_INFORMATION limits = {};
  limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
  if (!parent.value || !job.value || !SetInformationJobObject(job.value,
      JobObjectExtendedLimitInformation, &limits, sizeof(limits))) return Fail(67, "parent_job");
  std::array<Handle, 3> handles;
  const std::array<DWORD, 3> streams = {STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE};
  std::array<HANDLE, 3> inherited;
  for (size_t index = 0; index < streams.size(); ++index) {
    HANDLE value = GetStdHandle(streams[index]);
    if (index == 0 && (!value || value == INVALID_HANDLE_VALUE)) {
      SECURITY_ATTRIBUTES security = {sizeof(security), nullptr, TRUE};
      handles[index].value = CreateFileW(L"NUL", GENERIC_READ,
          FILE_SHARE_READ | FILE_SHARE_WRITE, &security, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
    } else if (!value || value == INVALID_HANDLE_VALUE || !DuplicateHandle(GetCurrentProcess(),
        value, GetCurrentProcess(), &handles[index].value, 0, TRUE, DUPLICATE_SAME_ACCESS)) return 68;
    if (!handles[index].value || handles[index].value == INVALID_HANDLE_VALUE) return 68;
    inherited[index] = handles[index].value;
  }
  SIZE_T size = 0;
  InitializeProcThreadAttributeList(nullptr, 1, 0, &size);
  std::vector<unsigned char> storage(size);
  auto* attributes = reinterpret_cast<LPPROC_THREAD_ATTRIBUTE_LIST>(storage.data());
  if (!size || !InitializeProcThreadAttributeList(attributes, 1, 0, &size)) return 69;
  if (!UpdateProcThreadAttribute(attributes, 0, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
      inherited.data(), sizeof(inherited), nullptr, nullptr)) {
    DeleteProcThreadAttributeList(attributes);
    return 69;
  }
  STARTUPINFOEXW startup = {};
  startup.StartupInfo.cb = sizeof(startup);
  startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
  startup.StartupInfo.hStdInput = inherited[0];
  startup.StartupInfo.hStdOutput = inherited[1];
  startup.StartupInfo.hStdError = inherited[2];
  startup.lpAttributeList = attributes;
  std::wstring command = cm_build::QuoteArgument(kPython) + L" -- " + cm_build::QuoteArgument(script);
  for (int index = 2; index < argc; ++index) {
    command += L" " + cm_build::QuoteArgument(setup && index == 2 ? std::wstring_view(combined) : argv[index]);
  }
  PROCESS_INFORMATION process = {};
  BOOL created = CreateProcessW(kPython, command.data(), nullptr, nullptr, TRUE,
      EXTENDED_STARTUPINFO_PRESENT | CREATE_SUSPENDED | CREATE_NO_WINDOW,
      nullptr, nullptr, &startup.StartupInfo, &process);
  DeleteProcThreadAttributeList(attributes);
  if (!created) return Fail(70, "create_python");
  Handle child{process.hProcess}, thread{process.hThread};
  if (!AssignProcessToJobObject(job.value, child.value) || ResumeThread(thread.value) == static_cast<DWORD>(-1)) {
    const DWORD error = GetLastError();
    TerminateProcess(child.value, 71);
    WaitForSingleObject(child.value, 10000);
    SetLastError(error);
    return Fail(71, "assign_resume");
  }
  const std::array<HANDLE, 2> waiting = {child.value, parent.value};
  if (WaitForMultipleObjects(2, waiting.data(), FALSE, INFINITE) != WAIT_OBJECT_0) {
    TerminateJobObject(job.value, 72);
    WaitForSingleObject(child.value, 10000);
    return 72;
  }
  DWORD result = 73;
  if (!GetExitCodeProcess(child.value, &result)) return 73;
  return static_cast<int>(result);
}
