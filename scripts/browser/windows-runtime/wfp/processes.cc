#include "plan.h"

#include <tlhelp32.h>

#include <set>

namespace core_wfp {

void RequireNoCoreProcesses(const Plan& plan) {
  std::vector<std::filesystem::path> paths;
  std::set<std::wstring> names;
  for (const auto& target : plan.targets) {
    auto path = plan.runtime / L"core" / Wide(target.relative);
    path.make_preferred();
    paths.push_back(path);
    names.insert(path.filename().wstring());
  }
  Handle snapshot(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0));
  if (snapshot.value == INVALID_HANDLE_VALUE) throw Error{"process_snapshot", GetLastError()};
  PROCESSENTRY32W entry{}; entry.dwSize = sizeof(entry);
  BOOL next = Process32FirstW(snapshot.value, &entry);
  if (!next && GetLastError() != ERROR_NO_MORE_FILES) throw Error{"process_first", GetLastError()};
  while (next) {
    bool candidate = false;
    for (const auto& name : names) candidate = candidate || _wcsicmp(name.c_str(), entry.szExeFile) == 0;
    if (candidate) {
      Handle process(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE, FALSE, entry.th32ProcessID));
      if (process.value == nullptr) {
        const auto error = GetLastError();
        if (error != ERROR_INVALID_PARAMETER) throw Error{"matching_process_unqueryable", error};
      } else if (WaitForSingleObject(process.value, 0) != WAIT_OBJECT_0) {
        std::array<wchar_t, 32768> image{}; DWORD size = static_cast<DWORD>(image.size());
        if (!QueryFullProcessImageNameW(process.value, 0, image.data(), &size)) {
          const DWORD error = GetLastError();
          if (WaitForSingleObject(process.value, 0) != WAIT_OBJECT_0) throw Error{"matching_process_image", error};
        } else {
          std::wstring path(image.data(), size);
          if (path.starts_with(L"\\\\?\\")) path = path.substr(4);
          for (const auto& target : paths)
            if (_wcsicmp(path.c_str(), target.c_str()) == 0) throw Error{"core_still_running_keep_block", ERROR_BUSY};
        }
      }
    }
    next = Process32NextW(snapshot.value, &entry);
    if (!next && GetLastError() != ERROR_NO_MORE_FILES) throw Error{"process_next", GetLastError()};
  }
}

}  // namespace core_wfp
