#include "pipe_fixture.h"

#include "launch.h"
#include "private_pipe.h"

#include <array>
#include <cerrno>
#include <cstdint>
#include <cstdlib>
#include <cwchar>
#include <limits>
#include <vector>

namespace gate {
namespace {

uintptr_t Number(const wchar_t* text) {
  Require(text && *text, "handle_text");
  wchar_t* end = nullptr;
  errno = 0;
  const unsigned long long value = std::wcstoull(text, &end, 10);
  Require(!errno && end && !*end && value && value <= std::numeric_limits<uintptr_t>::max() &&
          std::to_wstring(value) == text, "canonical_handle");
  return static_cast<uintptr_t>(value);
}

std::wstring Text(HANDLE handle) {
  return std::to_wstring(reinterpret_cast<uintptr_t>(handle));
}

struct Anonymous {
  Handle incoming;
  Handle outgoing;
};

Anonymous MakeAnonymous(bool inherit_read) {
  SECURITY_ATTRIBUTES attributes{sizeof(attributes), nullptr, TRUE};
  HANDLE incoming = nullptr;
  HANDLE outgoing = nullptr;
  Check(CreatePipe(&incoming, &outgoing, &attributes, 65536), "anonymous_pipe");
  Anonymous result{Handle(incoming), Handle(outgoing)};
  Check(SetHandleInformation(inherit_read ? outgoing : incoming, HANDLE_FLAG_INHERIT, 0), "anonymous_parent");
  return result;
}

void Case(const std::filesystem::path& executable, const std::wstring& name,
          unsigned variant, DWORD expected) {
  auto cdp_in = MakeAnonymous(true);
  auto cdp_out = MakeAnonymous(false);
  auto control = MakePrivatePipe(name + L"-control", variant != 2);
  auto network = MakePrivatePipe(name + L"-network");
  Handle alias;
  HANDLE control_child = control.client.get();
  HANDLE network_child = network.client.get();
  if (variant == 1) {
    HANDLE duplicated = nullptr;
    Check(DuplicateHandle(GetCurrentProcess(), control_child, GetCurrentProcess(),
        &duplicated, 0, TRUE, DUPLICATE_SAME_ACCESS), "duplicate_endpoint");
    alias.reset(duplicated);
    network_child = alias.get();
  } else if (variant == 3) {
    Check(SetHandleInformation(control.server.get(), HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT), "inherit_server");
    control_child = control.server.get();
  }
  SECURITY_ATTRIBUTES attributes{sizeof(attributes), nullptr, TRUE};
  std::vector<Handle> padding;
  for (unsigned index = 0; index < 64; ++index) {
    padding.emplace_back(CreateEventW(&attributes, TRUE, FALSE, nullptr));
    Check(padding.back().get() != nullptr, "padding_event");
  }
  Handle excluded(CreateEventW(&attributes, TRUE, FALSE, nullptr));
  Check(excluded.get() != nullptr, "excluded_event");
  std::vector<HANDLE> inherited{cdp_in.incoming.get(), cdp_out.outgoing.get(), control_child, network_child};
  if (variant == 4) inherited.push_back(excluded.get());
  std::wstring arguments = L"--pipe-child " + Text(inherited[0]) + L" " + Text(inherited[1]) + L" " +
      Text(inherited[2]) + L" " + Text(inherited[3]) + L" " + Text(excluded.get()) + L" " +
      std::to_wstring(GetCurrentProcessId());
  Child child;
  Spawn(executable, arguments, inherited, child);
  if (variant == 0) {
    const std::array<char, 1> request{'A'};
    WriteExact(cdp_in.outgoing.get(), request, false);
    std::array<char, 1> response{};
    ReadExact(cdp_out.incoming.get(), response, false);
    Require(response[0] == 'B', "cdp_echo");
    const std::array<char, 7> control_data{'c', 'o', 'n', 't', 'r', 'o', 'l'};
    WriteExact(control.server.get(), control_data, true);
    std::array<char, 7> echo{};
    ReadExact(control.server.get(), echo, true);
    Require(echo == control_data, "control_echo");
    const std::array<char, 7> network_data{'n', 'e', 't', 'w', 'o', 'r', 'k'};
    WriteExact(network.server.get(), network_data, true);
    ReadExact(network.server.get(), echo, true);
    Require(echo == network_data, "network_echo");
  }
  const DWORD code = Wait(child);
  if (code != expected) {
    const std::array<const char*, 5> labels{"child_contract_0", "child_contract_1",
        "child_contract_2", "child_contract_3", "child_contract_4"};
    throw Error(labels[variant], code);
  }
}

}  // namespace

int PipeChild(int argc, wchar_t** argv) {
  if (argc != 8) return 64;
  const HANDLE incoming = reinterpret_cast<HANDLE>(Number(argv[2]));
  const HANDLE outgoing = reinterpret_cast<HANDLE>(Number(argv[3]));
  const HANDLE control = reinterpret_cast<HANDLE>(Number(argv[4]));
  const HANDLE network = reinterpret_cast<HANDLE>(Number(argv[5]));
  const HANDLE excluded = reinterpret_cast<HANDLE>(Number(argv[6]));
  const uintptr_t server_value = Number(argv[7]);
  Require(server_value <= MAXDWORD, "server_pid");
  DWORD flags = 0;
  if (GetHandleInformation(excluded, &flags)) return 10;
  if (GetLastError() != ERROR_INVALID_HANDLE) return 11;
  if (GetFileType(incoming) != FILE_TYPE_PIPE || GetFileType(outgoing) != FILE_TYPE_PIPE) return 11;
  if (!ValidClient(control, static_cast<DWORD>(server_value)) ||
      !ValidClient(network, static_cast<DWORD>(server_value))) return 12;
  if (CompareObjectHandles(control, network)) return 13;
  if (!GetHandleInformation(control, &flags) || flags & HANDLE_FLAG_INHERIT ||
      !GetHandleInformation(network, &flags) || flags & HANDLE_FLAG_INHERIT) return 14;
  std::array<char, 1> request{};
  ReadExact(incoming, request, false);
  Require(request[0] == 'A', "child_cdp_request");
  const std::array<char, 1> response{'B'};
  WriteExact(outgoing, response, false);
  std::array<char, 7> bytes{};
  ReadExact(control, bytes, true);
  WriteExact(control, bytes, true);
  ReadExact(network, bytes, true);
  WriteExact(network, bytes, true);
  return 0;
}

unsigned RunPipeFixture(const std::filesystem::path& executable, const std::wstring& run) {
  const std::wstring prefix = L"\\\\.\\pipe\\cm-browser-gate-" + run + L"-" +
      std::to_wstring(GetCurrentProcessId());
  for (unsigned variant = 0; variant < 5; ++variant) {
    const std::array<DWORD, 5> expected{0, 13, 12, 12, 10};
    Case(executable, prefix + L"-" + std::to_wstring(variant), variant, expected[variant]);
  }
  return 5;
}

}  // namespace gate
