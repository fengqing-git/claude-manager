#include "launch.h"

#include <set>
#include <vector>

namespace gate {

Child::~Child() {
  job.reset();
  if (process.get()) WaitForSingleObject(process.get(), 5000);
}

void Spawn(const std::filesystem::path& executable, const std::wstring& arguments,
           std::span<const HANDLE> inherited, Child& child, const StandardIo* standard) {
  Require(!child.process.get() && !inherited.empty() && inherited.size() <= 8, "spawn_inputs");
  std::set<HANDLE> unique;
  for (HANDLE handle : inherited) {
    DWORD flags = 0;
    Check(GetHandleInformation(handle, &flags), "inherit_handle");
    Require(flags & HANDLE_FLAG_INHERIT, "inherit_flag");
    Require(unique.insert(handle).second, "duplicate_handle");
  }
  SIZE_T bytes = 0;
  InitializeProcThreadAttributeList(nullptr, 1, 0, &bytes);
  Require(bytes > 0 && bytes <= 65536, "attribute_size");
  std::vector<BYTE> storage(bytes);
  STARTUPINFOEXW startup{};
  startup.StartupInfo.cb = sizeof(startup);
  if (standard) {
    for (HANDLE handle : {standard->input, standard->output, standard->error})
      Require(unique.contains(handle), "standard_handle_not_listed");
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.StartupInfo.hStdInput = standard->input;
    startup.StartupInfo.hStdOutput = standard->output;
    startup.StartupInfo.hStdError = standard->error;
  }
  startup.lpAttributeList = reinterpret_cast<LPPROC_THREAD_ATTRIBUTE_LIST>(storage.data());
  Check(InitializeProcThreadAttributeList(startup.lpAttributeList, 1, 0, &bytes), "attribute_init");
  struct Attributes {
    LPPROC_THREAD_ATTRIBUTE_LIST value;
    ~Attributes() { DeleteProcThreadAttributeList(value); }
  } cleanup{startup.lpAttributeList};
  Check(UpdateProcThreadAttribute(startup.lpAttributeList, 0, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
      const_cast<HANDLE*>(inherited.data()), inherited.size_bytes(), nullptr, nullptr), "attribute_handles");
  Handle job(CreateJobObjectW(nullptr, nullptr));
  Check(job.get() != nullptr, "create_job");
  JOBOBJECT_EXTENDED_LIMIT_INFORMATION limits{};
  limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
  Check(SetInformationJobObject(job.get(), JobObjectExtendedLimitInformation, &limits, sizeof(limits)), "job_limits");
  std::wstring command = L"\"" + executable.wstring() + L"\" " + arguments;
  Require(command.size() < 32767 && executable.is_absolute(), "command_bound");
  PROCESS_INFORMATION process{};
  Check(CreateProcessW(executable.c_str(), command.data(), nullptr, nullptr, TRUE,
      EXTENDED_STARTUPINFO_PRESENT | CREATE_SUSPENDED | CREATE_NO_WINDOW, nullptr,
      executable.parent_path().c_str(), &startup.StartupInfo, &process), "spawn_child");
  child.process.reset(process.hProcess);
  child.thread.reset(process.hThread);
  child.job = std::move(job);
  child.pid = process.dwProcessId;
  if (!AssignProcessToJobObject(child.job.get(), child.process.get())) {
    const DWORD error = GetLastError();
    TerminateProcess(child.process.get(), 71);
    WaitForSingleObject(child.process.get(), 5000);
    throw Error("assign_job", error);
  }
  Require(ResumeThread(child.thread.get()) != static_cast<DWORD>(-1), "resume_child");
}

DWORD Wait(Child& child, DWORD timeout) {
  Require(timeout > 0 && timeout <= 900000, "wait_bound");
  Require(WaitForSingleObject(child.process.get(), timeout) == WAIT_OBJECT_0, "child_timeout");
  DWORD code = 0;
  Check(GetExitCodeProcess(child.process.get(), &code), "child_exit");
  JOBOBJECT_BASIC_ACCOUNTING_INFORMATION accounting{};
  const ULONGLONG deadline = GetTickCount64() + 5000;
  do {
    Check(QueryInformationJobObject(child.job.get(), JobObjectBasicAccountingInformation,
        &accounting, sizeof(accounting), nullptr), "job_accounting");
    if (!accounting.ActiveProcesses) break;
    Require(GetTickCount64() < deadline, "remaining_child");
    Sleep(5);
  } while (true);
  return code;
}

}  // namespace gate
