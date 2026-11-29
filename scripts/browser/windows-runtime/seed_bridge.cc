#include "bridge_paths.h"
#include "handles.h"

#include <aclapi.h>
#include <sddl.h>

#include <algorithm>
#include <cstring>
#include <string>

namespace {

struct Local {
  HLOCAL value = nullptr;
  ~Local() { if (value) LocalFree(value); }
};

std::filesystem::path Seed(const wchar_t* account) {
  gate::Require(account != nullptr, "seed_account");
  const std::wstring value(account);
  gate::Require(value.size() == 32 && std::all_of(value.begin(), value.end(), [](wchar_t c) {
    return (c >= L'0' && c <= L'9') || (c >= L'a' && c <= L'f');
  }), "seed_account_syntax");
  auto path = gate::BridgeRoot() / L"state/profiles" / value / L"identity.bin";
  gate::RequireOrdinaryPath(path.parent_path());
  return path;
}

DWORD OwnerOnly(HANDLE file) {
  PSID owner = nullptr;
  PACL acl = nullptr;
  PSECURITY_DESCRIPTOR descriptor = nullptr;
  const DWORD error = GetSecurityInfo(file, SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                                     &owner, nullptr, &acl, nullptr, &descriptor);
  if (error) return error;
  Local security{descriptor};
  SECURITY_DESCRIPTOR_CONTROL control = 0;
  DWORD revision = 0;
  if (!GetSecurityDescriptorControl(descriptor, &control, &revision)) return GetLastError();
  if (!(control & SE_DACL_PROTECTED)) return ERROR_ACCESS_DENIED;
  PSID expected = nullptr;
  if (!ConvertStringSidToSidW(gate::CurrentSid().c_str(), &expected)) return GetLastError();
  Local user{expected};
  PSID system = nullptr;
  if (!ConvertStringSidToSidW(L"S-1-5-18", &system)) return GetLastError();
  Local system_sid{system};
  if (!owner || !EqualSid(owner, expected) || !acl || acl->AceCount != 2) return ERROR_ACCESS_DENIED;
  bool own = false, kernel = false;
  for (DWORD index = 0; index < 2; ++index) {
    void* raw = nullptr;
    if (!GetAce(acl, index, &raw)) return GetLastError();
    auto* entry = static_cast<ACCESS_ALLOWED_ACE*>(raw);
    if (entry->Header.AceType != ACCESS_ALLOWED_ACE_TYPE || entry->Header.AceFlags != 0 ||
        ((entry->Mask & FILE_ALL_ACCESS) != FILE_ALL_ACCESS && entry->Mask != GENERIC_ALL))
      return ERROR_ACCESS_DENIED;
    if (EqualSid(&entry->SidStart, expected)) own = true;
    else if (EqualSid(&entry->SidStart, system)) kernel = true;
    else return ERROR_ACCESS_DENIED;
  }
  return own && kernel ? ERROR_SUCCESS : ERROR_ACCESS_DENIED;
}

template <typename Function>
DWORD Result(Function function) {
  try { function(); return ERROR_SUCCESS; }
  catch (const gate::Error& error) { return error.code ? error.code : ERROR_INVALID_DATA; }
  catch (...) { return ERROR_INVALID_DATA; }
}

}  // namespace

extern "C" __declspec(dllexport) DWORD WINAPI GateWriteSeed(const wchar_t* account, const BYTE* seed, DWORD size) {
  return Result([&] {
    gate::Require(seed && size == 32, "seed_write_size");
    const auto path = Seed(account);
    PSECURITY_DESCRIPTOR descriptor = nullptr;
    const std::wstring sddl = L"D:P(A;;GA;;;" + gate::CurrentSid() + L")(A;;GA;;;SY)";
    gate::Check(ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.c_str(), SDDL_REVISION_1,
        &descriptor, nullptr), "seed_security");
    Local security{descriptor};
    SECURITY_ATTRIBUTES attributes{sizeof(attributes), descriptor, FALSE};
    gate::Handle file(CreateFileW(path.c_str(), GENERIC_WRITE | READ_CONTROL, FILE_SHARE_READ,
        &attributes, CREATE_NEW, FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT, nullptr));
    gate::Check(file.get() != INVALID_HANDLE_VALUE, "seed_create");
    const DWORD protection = OwnerOnly(file.get());
    if (protection) throw gate::Error("seed_created_acl", protection);
    DWORD written = 0;
    gate::Check(WriteFile(file.get(), seed, size, &written, nullptr), "seed_write");
    gate::Require(written == 32, "seed_written_size");
    gate::Check(FlushFileBuffers(file.get()), "seed_flush");
  });
}

extern "C" __declspec(dllexport) DWORD WINAPI GateReadSeed(const wchar_t* account, BYTE* seed, DWORD size) {
  return Result([&] {
    gate::Require(seed && size == 32, "seed_read_size");
    const auto path = Seed(account);
    gate::Handle file(CreateFileW(path.c_str(), GENERIC_READ | READ_CONTROL, FILE_SHARE_READ, nullptr,
        OPEN_EXISTING, FILE_FLAG_OPEN_REPARSE_POINT, nullptr));
    gate::Check(file.get() != INVALID_HANDLE_VALUE, "seed_open");
    BY_HANDLE_FILE_INFORMATION info{};
    gate::Check(GetFileInformationByHandle(file.get(), &info), "seed_info");
    gate::Require(GetFileType(file.get()) == FILE_TYPE_DISK && !(info.dwFileAttributes &
        (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY)) && info.nNumberOfLinks == 1 &&
        info.nFileSizeHigh == 0 && info.nFileSizeLow == 32, "seed_file_shape");
    const DWORD protection = OwnerOnly(file.get());
    if (protection) throw gate::Error("seed_read_acl", protection);
    DWORD read = 0;
    gate::Check(ReadFile(file.get(), seed, size, &read, nullptr), "seed_read");
    gate::Require(read == 32, "seed_read_count");
  });
}
