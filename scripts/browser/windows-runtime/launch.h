#pragma once

#include "handles.h"

#include <filesystem>
#include <span>
#include <string>

namespace gate {

struct Child {
  Handle process;
  Handle thread;
  Handle job;
  DWORD pid = 0;
  Child() = default;
  Child(const Child&) = delete;
  Child& operator=(const Child&) = delete;
  ~Child();
};

struct StandardIo {
  HANDLE input;
  HANDLE output;
  HANDLE error;
};

void Spawn(const std::filesystem::path& executable, const std::wstring& arguments,
           std::span<const HANDLE> inherited, Child& child, const StandardIo* standard = nullptr);
DWORD Wait(Child& child, DWORD timeout = 10000);

}  // namespace gate
