#include "python_host.h"

#include "launch.h"

#include <array>
#include <string>

namespace gate {

DWORD RunPython(const Context& context, bool prerequisites) {
  const auto python = context.root / L"runtime/python/python.exe";
  const auto script = context.root / L"runtime_entry.py";
  Require(std::filesystem::is_regular_file(python) && std::filesystem::is_regular_file(script), "python_assets");
  SECURITY_ATTRIBUTES attributes{sizeof(attributes), nullptr, TRUE};
  Handle null(CreateFileW(L"NUL", GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE,
      &attributes, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr));
  Check(null.get() != INVALID_HANDLE_VALUE, "python_null");
  const auto log_path = context.root / L"state" /
      (prerequisites ? L"prerequisites-python.log" : L"browser-python.log");
  Handle log(CreateFileW(log_path.c_str(), GENERIC_WRITE, FILE_SHARE_READ,
      &attributes, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, nullptr));
  Check(log.get() != INVALID_HANDLE_VALUE, "python_log");
  const std::wstring arguments = L"-I -u \"" + script.wstring() + L"\" " +
      (prerequisites ? L"--prerequisites" : L"--acknowledge-core-diagnostic-only");
  const std::array<HANDLE, 2> inherited{null.get(), log.get()};
  const StandardIo standard{null.get(), log.get(), log.get()};
  Child child;
  Spawn(python, arguments, inherited, child, &standard);
  return Wait(child, prerequisites ? 60000 : 900000);
}

}  // namespace gate
