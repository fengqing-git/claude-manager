#include <windows.h>
#include <tlhelp32.h>

#include <array>
#include <cstdio>
#include <string>
#include <vector>

#include "dispatch_paths.h"

namespace {

struct Handle {
  HANDLE value = nullptr;
  ~Handle() {
    if (value && value != INVALID_HANDLE_VALUE) CloseHandle(value);
  }
};

int Fail(int result, const char* stage) {
  std::fprintf(stderr, "cm_build_job stage=%s win32=%lu\n", stage,
               GetLastError());
  return result;
}

HANDLE ParentProcess() {
  Handle snapshot{CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)};
  if (snapshot.value == INVALID_HANDLE_VALUE) return nullptr;
  PROCESSENTRY32W entry = {};
  entry.dwSize = sizeof(entry);
  DWORD parent_id = 0;
  if (Process32FirstW(snapshot.value, &entry)) {
    do {
      if (entry.th32ProcessID == GetCurrentProcessId()) {
        parent_id = entry.th32ParentProcessID;
        break;
      }
    } while (Process32NextW(snapshot.value, &entry));
  }
  HANDLE parent = OpenProcess(SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
                              FALSE, parent_id);
  FILETIME born, own, exited, kernel, user;
  if (!parent || !GetProcessTimes(parent, &born, &exited, &kernel, &user) ||
      !GetProcessTimes(GetCurrentProcess(), &own, &exited, &kernel, &user) ||
      CompareFileTime(&born, &own) >= 0 ||
      WaitForSingleObject(parent, 0) != WAIT_TIMEOUT) {
    if (parent) CloseHandle(parent);
    return nullptr;
  }
  return parent;
}

}  // namespace

int wmain(int argc, wchar_t** argv) {
  if (argc < 2) return 64;
  std::wstring executable;
  Handle image{cm_build::OpenCanonicalFile(argv[1], &executable)};
  if (executable.empty() ||
      _wcsicmp(executable.c_str(), cm_build::AbsolutePath(argv[1]).c_str())) {
    return 65;
  }
  Handle parent{ParentProcess()};
  Handle job{CreateJobObjectW(nullptr, nullptr)};
  JOBOBJECT_EXTENDED_LIMIT_INFORMATION limits = {};
  limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
  if (!parent.value || !job.value ||
      !SetInformationJobObject(job.value, JobObjectExtendedLimitInformation,
                               &limits, sizeof(limits))) {
    return Fail(66, "parent_job");
  }
  std::array<Handle, 3> handles;
  std::array<HANDLE, 3> inherited;
  const std::array<DWORD, 3> streams = {
      STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE};
  for (size_t index = 0; index < streams.size(); ++index) {
    HANDLE value = GetStdHandle(streams[index]);
    if (index == 0 && (!value || value == INVALID_HANDLE_VALUE)) {
      SECURITY_ATTRIBUTES security = {sizeof(security), nullptr, TRUE};
      handles[index].value = CreateFileW(
          L"NUL", GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, &security,
          OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
    } else if (!value || value == INVALID_HANDLE_VALUE ||
               !DuplicateHandle(GetCurrentProcess(), value, GetCurrentProcess(),
                                &handles[index].value, 0, TRUE,
                                DUPLICATE_SAME_ACCESS)) {
      return Fail(67, "duplicate_stdio");
    }
    if (!handles[index].value || handles[index].value == INVALID_HANDLE_VALUE) {
      return Fail(67, "stdio");
    }
    inherited[index] = handles[index].value;
  }
  SIZE_T size = 0;
  InitializeProcThreadAttributeList(nullptr, 1, 0, &size);
  std::vector<unsigned char> storage(size);
  auto* attributes =
      reinterpret_cast<LPPROC_THREAD_ATTRIBUTE_LIST>(storage.data());
  if (!size || !InitializeProcThreadAttributeList(attributes, 1, 0, &size)) {
    return Fail(68, "attributes");
  }
  if (!UpdateProcThreadAttribute(attributes, 0, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
                                 inherited.data(), sizeof(inherited), nullptr,
                                 nullptr)) {
    DeleteProcThreadAttributeList(attributes);
    return Fail(68, "stdio_whitelist");
  }
  STARTUPINFOEXW startup = {};
  startup.StartupInfo.cb = sizeof(startup);
  startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
  startup.StartupInfo.hStdInput = inherited[0];
  startup.StartupInfo.hStdOutput = inherited[1];
  startup.StartupInfo.hStdError = inherited[2];
  startup.lpAttributeList = attributes;
  std::wstring command = cm_build::QuoteArgument(executable);
  for (int index = 2; index < argc; ++index) {
    command += L" " + cm_build::QuoteArgument(argv[index]);
  }
  PROCESS_INFORMATION process = {};
  BOOL created = CreateProcessW(
      executable.c_str(), command.data(), nullptr, nullptr, TRUE,
      EXTENDED_STARTUPINFO_PRESENT | CREATE_SUSPENDED | CREATE_NO_WINDOW, nullptr,
      nullptr, &startup.StartupInfo, &process);
  DeleteProcThreadAttributeList(attributes);
  if (!created) return Fail(69, "create_child");
  Handle child{process.hProcess}, thread{process.hThread};
  if (!AssignProcessToJobObject(job.value, child.value) ||
      ResumeThread(thread.value) == static_cast<DWORD>(-1)) {
    DWORD error = GetLastError();
    TerminateProcess(child.value, 70);
    WaitForSingleObject(child.value, 10000);
    SetLastError(error);
    return Fail(70, "assign_resume");
  }
  const std::array<HANDLE, 2> waiting = {child.value, parent.value};
  if (WaitForMultipleObjects(2, waiting.data(), FALSE, INFINITE) != WAIT_OBJECT_0) {
    TerminateJobObject(job.value, 71);
    WaitForSingleObject(child.value, 10000);
    return 71;
  }
  DWORD result = 72;
  if (!GetExitCodeProcess(child.value, &result)) return Fail(72, "exit_code");
  return static_cast<int>(result);
}
