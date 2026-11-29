#include <windows.h>
#include <tlhelp32.h>

#include <array>
#include <cstdio>
#include <cwchar>
#include <filesystem>
#include <string>
#include <vector>

namespace {

struct Handle {
  HANDLE value = nullptr;
  ~Handle() { if (value && value != INVALID_HANDLE_VALUE) CloseHandle(value); }
};

std::wstring Quote(std::wstring_view value) {
  std::wstring result = L"\"";
  size_t slashes = 0;
  for (wchar_t character : value) {
    if (character == L'\\') { ++slashes; continue; }
    result.append(character == L'"' ? slashes * 2 + 1 : slashes, L'\\');
    result.push_back(character);
    slashes = 0;
  }
  result.append(slashes * 2, L'\\');
  result.push_back(L'"');
  return result;
}

HANDLE Parent() {
  Handle snapshot{CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)};
  if (snapshot.value == INVALID_HANDLE_VALUE) return nullptr;
  PROCESSENTRY32W entry{};
  entry.dwSize = sizeof(entry);
  DWORD pid = 0;
  if (Process32FirstW(snapshot.value, &entry)) do {
    if (entry.th32ProcessID == GetCurrentProcessId()) { pid = entry.th32ParentProcessID; break; }
  } while (Process32NextW(snapshot.value, &entry));
  HANDLE process = OpenProcess(SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
  FILETIME born{}, own{}, exited{}, kernel{}, user{};
  if (!process || !GetProcessTimes(process, &born, &exited, &kernel, &user) ||
      !GetProcessTimes(GetCurrentProcess(), &own, &exited, &kernel, &user) || CompareFileTime(&born, &own) > 0) {
    if (process) CloseHandle(process);
    return nullptr;
  }
  return process;
}

bool Ordinary(const std::filesystem::path& path) {
  for (auto current = path; !current.empty();) {
    DWORD attributes = GetFileAttributesW(current.c_str());
    if (attributes == INVALID_FILE_ATTRIBUTES || attributes & FILE_ATTRIBUTE_REPARSE_POINT) return false;
    auto parent = current.parent_path();
    if (parent == current) break;
    current = parent;
  }
  return true;
}

}  // namespace

int wmain(int argc, wchar_t** argv) {
  const bool stdio = argc == 3 && std::wcscmp(argv[1], L"--harness-stdio") == 0;
  if (argc < 2 || (!stdio && std::wcscmp(argv[1], L"test") && std::wcscmp(argv[1], L"fmt") && std::wcscmp(argv[1], L"clippy"))) return 64;
  std::array<wchar_t, 32768> filename{};
  DWORD length = GetModuleFileNameW(nullptr, filename.data(), static_cast<DWORD>(filename.size()));
  if (!length || length >= filename.size()) return 65;
  const auto root = std::filesystem::path(filename.data()).parent_path().parent_path();
  if (root.parent_path() != L"D:\\cm-browser-core-gate\\a439552780d64d54903e6a61a5c29647\\rust-harness" ||
      root.filename().wstring().size() != 32) return 65;
  const auto executable = root / (stdio ? L"target/x86_64-pc-windows-msvc/debug/cm-browser-gate-harness.exe" : L"rust/bin/cargo.exe");
  if (!Ordinary(executable)) return 65;
  std::wstring command = Quote(executable.wstring());
  if (stdio) {
    const std::filesystem::path config(argv[2]);
    if (config != config.lexically_normal() || config.parent_path().parent_path() != root / L"state" ||
        config.filename() != L"config.json" || !config.parent_path().filename().wstring().starts_with(L"stdio-") ||
        !Ordinary(config)) return 65;
    command += L" --config " + Quote(config.wstring());
  } else {
    for (int index = 1; index < argc; ++index) command += L" " + Quote(argv[index]);
  }
  if (command.size() >= 32767) return 65;
  Handle parent{Parent()}, job{CreateJobObjectW(nullptr, nullptr)};
  JOBOBJECT_EXTENDED_LIMIT_INFORMATION limits{};
  limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
  if (!parent.value || !job.value || !SetInformationJobObject(job.value, JobObjectExtendedLimitInformation,
      &limits, sizeof(limits))) return 66;
  std::array<Handle, 3> handles;
  std::array<HANDLE, 3> inherited{};
  const std::array<DWORD, 3> streams{STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE};
  for (size_t index = 0; index < streams.size(); ++index) {
    HANDLE original = GetStdHandle(streams[index]);
    if (!original || original == INVALID_HANDLE_VALUE || !DuplicateHandle(GetCurrentProcess(), original,
        GetCurrentProcess(), &handles[index].value, 0, TRUE, DUPLICATE_SAME_ACCESS)) return 67;
    inherited[index] = handles[index].value;
  }
  SIZE_T size = 0;
  InitializeProcThreadAttributeList(nullptr, 1, 0, &size);
  if (!size || size > 65536) return 68;
  std::vector<BYTE> storage(size);
  auto* attributes = reinterpret_cast<LPPROC_THREAD_ATTRIBUTE_LIST>(storage.data());
  if (!InitializeProcThreadAttributeList(attributes, 1, 0, &size)) return 68;
  if (!UpdateProcThreadAttribute(attributes, 0, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, inherited.data(),
      sizeof(inherited), nullptr, nullptr)) { DeleteProcThreadAttributeList(attributes); return 68; }
  STARTUPINFOEXW startup{};
  startup.StartupInfo.cb = sizeof(startup);
  startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
  startup.StartupInfo.hStdInput = inherited[0];
  startup.StartupInfo.hStdOutput = inherited[1];
  startup.StartupInfo.hStdError = inherited[2];
  startup.lpAttributeList = attributes;
  PROCESS_INFORMATION process{};
  BOOL created = CreateProcessW(executable.c_str(), command.data(), nullptr, nullptr, TRUE,
      EXTENDED_STARTUPINFO_PRESENT | CREATE_SUSPENDED | CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS,
      nullptr, (root / L"source/spikes/browser").c_str(), &startup.StartupInfo, &process);
  DeleteProcThreadAttributeList(attributes);
  if (!created) return 69;
  Handle child{process.hProcess}, thread{process.hThread};
  if (!AssignProcessToJobObject(job.value, child.value) || ResumeThread(thread.value) == static_cast<DWORD>(-1)) {
    TerminateProcess(child.value, 70);
    WaitForSingleObject(child.value, 5000);
    return 70;
  }
  const std::array<HANDLE, 2> waiting{child.value, parent.value};
  if (WaitForMultipleObjects(2, waiting.data(), FALSE, 900000) != WAIT_OBJECT_0) {
    TerminateJobObject(job.value, 71);
    WaitForSingleObject(child.value, 5000);
    return 71;
  }
  DWORD code = 72;
  if (!GetExitCodeProcess(child.value, &code)) return 72;
  JOBOBJECT_BASIC_ACCOUNTING_INFORMATION accounting{};
  ULONGLONG deadline = GetTickCount64() + 10000;
  do {
    if (!QueryInformationJobObject(job.value, JobObjectBasicAccountingInformation, &accounting, sizeof(accounting), nullptr)) return 73;
    if (!accounting.ActiveProcesses) break;
    if (GetTickCount64() >= deadline) {
      TerminateJobObject(job.value, 74);
      return 74;
    }
    Sleep(20);
  } while (true);
  std::fprintf(stderr, "cm_rust_owned_job primary_exit=%lu remaining=0 forced=0\n", code);
  return static_cast<int>(code);
}
