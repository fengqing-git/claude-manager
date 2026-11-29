#pragma once

#include "handles.h"

#include <span>
#include <string>

namespace gate {

struct PrivatePipe {
  Handle server;
  Handle client;
};

PrivatePipe MakePrivatePipe(const std::wstring& name, bool asynchronous = true);
bool ValidClient(HANDLE handle, DWORD expected_server);
void ReadExact(HANDLE handle, std::span<char> bytes, bool asynchronous);
void WriteExact(HANDLE handle, std::span<const char> bytes, bool asynchronous);

}  // namespace gate
