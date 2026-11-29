#pragma once

#include <windows.h>

#include <filesystem>
#include <string>

namespace gate {

struct Context {
  std::filesystem::path executable;
  std::filesystem::path root;
  std::wstring run;
  std::wstring console_sid;
  std::wstring ssh_sid;
  DWORD session = 0;
};

Context LoadContext();
void RequireInteractive(const Context& context);
void WriteReport(const Context& context, const std::wstring& filename, const std::string& json);

}  // namespace gate
