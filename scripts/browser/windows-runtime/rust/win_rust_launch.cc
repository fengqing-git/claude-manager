#include <windows.h>
#include <bcrypt.h>
#include <tlhelp32.h>

#include <array>
#include <cerrno>
#include <cstdio>
#include <cstdlib>
#include <cwchar>
#include <filesystem>
#include <string>
#include <vector>

namespace {

struct Handle {
  HANDLE value = nullptr;
  Handle() = default;
  explicit Handle(HANDLE handle) : value(handle) {}
  Handle(const Handle&) = delete;
  Handle& operator=(const Handle&) = delete;
  ~Handle() { if (value && value != INVALID_HANDLE_VALUE) CloseHandle(value); }
};

bool Hex(std::wstring_view text, size_t length) {
  if (text.size() != length) return false;
  for (wchar_t character : text) {
    if (!((character >= L'0' && character <= L'9') ||
          (character >= L'a' && character <= L'f'))) return false;
  }
  return true;
}

bool Number(const wchar_t* text, ULONGLONG maximum, ULONGLONG& value) {
  wchar_t* end = nullptr;
  errno = 0;
  value = std::wcstoull(text, &end, 10);
  return !errno && end && !*end && value && value <= maximum && std::to_wstring(value) == text;
}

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
  return result + L'"';
}

bool Ordinary(const std::filesystem::path& path) {
  for (auto current = path; !current.empty();) {
    const DWORD attributes = GetFileAttributesW(current.c_str());
    if (attributes == INVALID_FILE_ATTRIBUTES || attributes & FILE_ATTRIBUTE_REPARSE_POINT) return false;
    const auto parent = current.parent_path();
    if (parent == current) break;
    current = parent;
  }
  return true;
}

bool Digest(HANDLE file, std::wstring_view expected) {
  BCRYPT_ALG_HANDLE algorithm = nullptr;
  BCRYPT_HASH_HANDLE hash = nullptr;
  bool okay = BCryptOpenAlgorithmProvider(&algorithm, BCRYPT_SHA256_ALGORITHM, nullptr, 0) >= 0;
  if (okay) okay = BCryptCreateHash(algorithm, &hash, nullptr, 0, nullptr, 0, 0) >= 0;
  std::array<UCHAR, 65536> buffer{};
  while (okay) {
    DWORD count = 0;
    if (!ReadFile(file, buffer.data(), static_cast<DWORD>(buffer.size()), &count, nullptr)) { okay = false; break; }
    if (!count) break;
    okay = BCryptHashData(hash, buffer.data(), count, 0) >= 0;
  }
  std::array<UCHAR, 32> digest{};
  if (okay) okay = BCryptFinishHash(hash, digest.data(), static_cast<ULONG>(digest.size()), 0) >= 0;
  if (hash) BCryptDestroyHash(hash);
  if (algorithm) BCryptCloseAlgorithmProvider(algorithm, 0);
  constexpr wchar_t digits[] = L"0123456789abcdef";
  std::wstring actual;
  for (UCHAR byte : digest) { actual.push_back(digits[byte >> 4]); actual.push_back(digits[byte & 15]); }
  return okay && actual == expected;
}

bool FinalPath(HANDLE file, const std::filesystem::path& path) {
  std::array<wchar_t, 32768> final{};
  const DWORD count = GetFinalPathNameByHandleW(file, final.data(), static_cast<DWORD>(final.size()), 0);
  return count && count < final.size() && L"\\\\?\\" + path.wstring() == final.data();
}

bool Directory(const std::filesystem::path& path, Handle& directory) {
  directory.value = CreateFileW(path.c_str(), FILE_READ_ATTRIBUTES, FILE_SHARE_READ, nullptr,
      OPEN_EXISTING, FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS, nullptr);
  BY_HANDLE_FILE_INFORMATION info{};
  return directory.value != INVALID_HANDLE_VALUE && GetFileInformationByHandle(directory.value, &info) &&
      (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) && !(info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) &&
      FinalPath(directory.value, path);
}

bool File(const std::filesystem::path& path, ULONGLONG size, ULONGLONG identity,
          std::wstring_view digest, Handle& file) {
  if (!Ordinary(path)) return false;
  file.value = CreateFileW(path.c_str(), GENERIC_READ, FILE_SHARE_READ, nullptr, OPEN_EXISTING,
                           FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_SEQUENTIAL_SCAN, nullptr);
  BY_HANDLE_FILE_INFORMATION info{};
  if (file.value == INVALID_HANDLE_VALUE || !GetFileInformationByHandle(file.value, &info) ||
      info.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) ||
      info.nNumberOfLinks != 1 || (static_cast<ULONGLONG>(info.nFileSizeHigh) << 32 | info.nFileSizeLow) != size ||
      (identity && (static_cast<ULONGLONG>(info.nFileIndexHigh) << 32 | info.nFileIndexLow) != identity)) return false;
  return FinalPath(file.value, path) && Digest(file.value, digest);
}

HANDLE Parent() {
  Handle snapshot(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0));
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

int Run(const std::filesystem::path& executable, const std::filesystem::path& config,
        const std::filesystem::path& directory) {
  Handle parent(Parent()), job(CreateJobObjectW(nullptr, nullptr));
  JOBOBJECT_EXTENDED_LIMIT_INFORMATION limits{};
  limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
  if (!parent.value || !job.value || !SetInformationJobObject(job.value, JobObjectExtendedLimitInformation,
      &limits, sizeof(limits))) return 66;
  std::array<Handle, 3> copies;
  std::array<HANDLE, 3> inherited{};
  const std::array<DWORD, 3> streams{STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE};
  for (size_t index = 0; index < streams.size(); ++index) {
    if (!DuplicateHandle(GetCurrentProcess(), GetStdHandle(streams[index]), GetCurrentProcess(),
        &copies[index].value, 0, TRUE, DUPLICATE_SAME_ACCESS)) return 67;
    inherited[index] = copies[index].value;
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
  auto command = Quote(executable.wstring()) + L" --config " + Quote(config.wstring());
  const BOOL created = CreateProcessW(executable.c_str(), command.data(), nullptr, nullptr, TRUE,
      EXTENDED_STARTUPINFO_PRESENT | CREATE_SUSPENDED | CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS,
      nullptr, directory.c_str(), &startup.StartupInfo, &process);
  DeleteProcThreadAttributeList(attributes);
  if (!created) return 69;
  Handle child(process.hProcess), thread(process.hThread);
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
  const ULONGLONG deadline = GetTickCount64() + 10000;
  do {
    if (!QueryInformationJobObject(job.value, JobObjectBasicAccountingInformation, &accounting, sizeof(accounting), nullptr)) return 73;
    if (!accounting.ActiveProcesses) break;
    if (GetTickCount64() >= deadline) { TerminateJobObject(job.value, 74); return 74; }
    Sleep(20);
  } while (true);
  std::fprintf(stderr, "cm_gui_rust_owned_job primary_exit=%lu remaining=0 forced=0\n", code);
  return static_cast<int>(code);
}

}  // namespace

int wmain(int argc, wchar_t** argv) {
  if (argc != 7 || !Hex(argv[2], 64) || !Hex(argv[5], 64)) return 64;
  ULONGLONG size = 0, identity = 0, config_size = 0;
  if (!Number(argv[3], 64 * 1024 * 1024, size) || !Number(argv[4], MAXULONGLONG, identity) ||
      !Number(argv[6], 16384, config_size)) return 64;
  std::array<wchar_t, 32768> filename{};
  const DWORD length = GetModuleFileNameW(nullptr, filename.data(), static_cast<DWORD>(filename.size()));
  if (!length || length >= filename.size()) return 65;
  const std::filesystem::path module(filename.data());
  const auto broker = module.parent_path(), root = broker.parent_path();
  const std::filesystem::path config(argv[1]);
  const auto config_directory = config.parent_path();
  const auto label = config_directory.filename().wstring();
  if (module.filename() != L"win-rust-launch.exe" || broker.filename() != L"broker" ||
      root.parent_path() != L"D:\\cm-browser-runtime-gate" || !Hex(root.filename().wstring(), 32) ||
      config != config.lexically_normal() || config.filename() != L"config.json" ||
      config_directory.parent_path() != root / L"state" || !label.starts_with(L"rust-broker-") ||
      !Hex(std::wstring_view(label).substr(12), 32)) return 65;
  const std::array<std::filesystem::path, 5> paths{
      root.parent_path(), root, broker, root / L"state", config_directory};
  std::array<Handle, 5> directories;
  for (size_t index = 0; index < paths.size(); ++index) {
    if (!Directory(paths[index], directories[index])) return 65;
  }
  Handle binary, settings;
  const auto executable = broker / L"cm-browser-gate-harness.exe";
  if (!File(executable, size, identity, argv[2], binary) ||
      !File(config, config_size, 0, argv[5], settings)) return 65;
  return Run(executable, config, root);
}
