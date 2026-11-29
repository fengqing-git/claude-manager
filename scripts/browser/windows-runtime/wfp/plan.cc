#include "plan.h"

#include <aclapi.h>
#include <sddl.h>

#include <algorithm>
#include <cctype>
#include <set>
#include <sstream>

namespace core_wfp {
namespace {

std::vector<BYTE> UserSid() {
  Handle token;
  if (!OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &token.value)) throw Error{"token_open", GetLastError()};
  DWORD size = 0;
  GetTokenInformation(token.value, TokenUser, nullptr, 0, &size);
  Require(size > 0 && size <= 65536, "token_size");
  std::vector<BYTE> data(size);
  if (!GetTokenInformation(token.value, TokenUser, data.data(), size, &size)) throw Error{"token_user", GetLastError()};
  const PSID sid = reinterpret_cast<TOKEN_USER*>(data.data())->User.Sid;
  std::vector<BYTE> copy(GetLengthSid(sid));
  if (!CopySid(static_cast<DWORD>(copy.size()), copy.data(), sid)) throw Error{"token_copy_sid", GetLastError()};
  return copy;
}
void Private(HANDLE file) {
  PSID owner = nullptr; PACL acl = nullptr; PSECURITY_DESCRIPTOR descriptor = nullptr;
  Check(GetSecurityInfo(file, SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                        &owner, nullptr, &acl, nullptr, &descriptor), "plan_security");
  struct Local { HLOCAL value; ~Local() { LocalFree(value); } } allocation{descriptor};
  const auto me = UserSid();
  PSID system = nullptr;
  if (!ConvertStringSidToSidW(L"S-1-5-18", &system)) throw Error{"system_sid", GetLastError()};
  Local system_allocation{system};
  SECURITY_DESCRIPTOR_CONTROL control = 0; DWORD revision = 0;
  if (!GetSecurityDescriptorControl(descriptor, &control, &revision)) throw Error{"plan_control", GetLastError()};
  Require(owner && EqualSid(owner, const_cast<BYTE*>(me.data())) && acl && acl->AceCount == 2 &&
          (control & SE_DACL_PROTECTED), "plan_private_owner");
  bool own = false, kernel = false;
  for (DWORD index = 0; index < 2; ++index) {
    void* raw = nullptr;
    if (!GetAce(acl, index, &raw)) throw Error{"plan_ace", GetLastError()};
    const auto* entry = static_cast<ACCESS_ALLOWED_ACE*>(raw);
    Require(entry->Header.AceType == ACCESS_ALLOWED_ACE_TYPE && entry->Header.AceFlags == 0 &&
            ((entry->Mask & FILE_ALL_ACCESS) == FILE_ALL_ACCESS || entry->Mask == GENERIC_ALL), "plan_ace_shape");
    if (EqualSid(const_cast<DWORD*>(&entry->SidStart), const_cast<BYTE*>(me.data()))) own = true;
    else if (EqualSid(const_cast<DWORD*>(&entry->SidStart), system)) kernel = true;
    else throw Error{"plan_foreign_ace", ERROR_ACCESS_DENIED};
  }
  Require(own && kernel, "plan_exact_principals");
}
unsigned long long Number(const std::string& value, unsigned long long maximum) {
  Require(!value.empty() && value.size() <= 20 && (value == "0" || value.front() != '0') &&
          std::all_of(value.begin(), value.end(), [](char c) { return c >= '0' && c <= '9'; }), "canonical_number");
  size_t used = 0; const auto result = std::stoull(value, &used);
  Require(used == value.size() && result <= maximum, "bounded_number");
  return result;
}
bool Reserved(std::string value) {
  std::transform(value.begin(), value.end(), value.begin(), [](char c) { return static_cast<char>(std::toupper(static_cast<unsigned char>(c))); });
  value = value.substr(0, value.find('.'));
  if (value == "CON" || value == "PRN" || value == "AUX" || value == "NUL") return true;
  return value.size() == 4 && (value.starts_with("COM") || value.starts_with("LPT")) && value[3] >= '1' && value[3] <= '9';
}

}  // namespace

std::string ReadPrivatePlan(const std::filesystem::path& path) {
  auto file = OpenRegular(path, 1024 * 1024);
  Private(file.value);
  const auto size = FileSize(file.value);
  Require(size > 0, "nonempty_plan");
  std::string data(static_cast<size_t>(size), '\0'); DWORD count = 0;
  if (!ReadFile(file.value, data.data(), static_cast<DWORD>(data.size()), &count, nullptr)) throw Error{"plan_read", GetLastError()};
  Require(count == size, "plan_complete_read");
  return data;
}
bool RelativeExecutable(const std::string& value) {
  if (value.empty() || value.size() > 512 || value.front() == '/' || value.back() == '/' || value.find("//") != std::string::npos) return false;
  for (char c : value) if (!(c >= 'a' && c <= 'z') && !(c >= 'A' && c <= 'Z') && !(c >= '0' && c <= '9') &&
                            c != '_' && c != '-' && c != '+' && c != '.' && c != '/') return false;
  std::istringstream parts(value); std::string part, last;
  while (std::getline(parts, part, '/')) {
    if (part.empty() || part == "." || part == ".." || part.back() == '.' || Reserved(part)) return false;
    last = part;
  }
  std::transform(last.begin(), last.end(), last.begin(), [](char c) { return static_cast<char>(std::tolower(static_cast<unsigned char>(c))); });
  const std::set<std::string> forbidden = {"python.exe", "pythonw.exe", "cm-browser-gate-harness.exe", "harness-job.exe",
      "wfp-controller.exe", "gui-fixture.exe", "claude-manager.exe", "win-rust-launch.exe"};
  return last.ends_with(".exe") && !forbidden.contains(last);
}
Plan ParsePlan(const std::string& bytes, const std::string& expected_run) {
  Require(bytes.size() > 0 && bytes.size() <= 1024 * 1024 && bytes.back() == '\n' &&
          std::all_of(bytes.begin(), bytes.end(), [](char c) { return c == '\n' || (c >= 32 && c < 127); }), "plan_ascii_format");
  std::istringstream input(bytes); std::vector<std::string> lines; std::string line;
  while (std::getline(input, line)) { Require(line.size() <= 16384 && lines.size() < 1420, "plan_line_bound"); lines.push_back(line); }
  Require(lines.size() >= 19 && lines[0] == "CM_CORE_WFP_V2" && Nonce(lines[1]) && lines[1] == expected_run, "plan_identity");
  Plan plan; plan.run = lines[1]; plan.runtime = Wide(lines[2]); plan.stage_sha256 = lines[3]; plan.source_sha256 = lines[4];
  Require(plan.runtime == plan.runtime.lexically_normal() && plan.runtime.parent_path() == L"D:\\cm-browser-runtime-gate" &&
          Nonce(Narrow(plan.runtime.filename().wstring())) && Narrow(plan.runtime.wstring()) == lines[2], "exact_runtime_root");
  Require(Hex(plan.stage_sha256, 32) && Hex(plan.source_sha256, 32), "plan_integrity_pins");
  plan.sublayer = ParseGuid(lines[5]);
  const auto count = Number(lines[6], 128);
  Require(count > 0 && lines.size() == 8 + count * 11, "plan_target_count");
  plan.reader_sid = Wide(lines[7]);
  Require(plan.reader_sid.starts_with(L"S-1-5-21-") &&
          std::all_of(plan.reader_sid.begin(), plan.reader_sid.end(), [](wchar_t c) {
            return (c >= L'0' && c <= L'9') || c == L'-' || c == L'S';
          }), "local_console_reader_sid");
  PSID reader = nullptr;
  if (!ConvertStringSidToSidW(plan.reader_sid.c_str(), &reader)) throw Error{"reader_sid", GetLastError()};
  LPWSTR canonical = nullptr;
  if (!ConvertSidToStringSidW(reader, &canonical)) {
    const auto code = GetLastError(); LocalFree(reader); throw Error{"reader_sid_text", code};
  }
  const bool valid_reader = plan.reader_sid == canonical && IsValidSid(reader) && *GetSidSubAuthorityCount(reader) == 5 &&
      *GetSidSubAuthority(reader, 0) == 21;
  LocalFree(canonical);
  LocalFree(reader);
  Require(valid_reader, "canonical_local_console_reader");
  std::set<std::string> keys{lines[5]}, paths; bool chrome = false;
  for (size_t index = 0; index < count; ++index) {
    const size_t offset = 8 + index * 11; Target target;
    target.relative = lines[offset]; target.sha256 = lines[offset + 1]; target.file_id = lines[offset + 3];
    Require(RelativeExecutable(target.relative) && Hex(target.sha256, 32), "plan_core_executable");
    target.bytes = Number(lines[offset + 2], 4ULL * 1024 * 1024 * 1024);
    Require(target.bytes > 0 && !target.file_id.empty() && target.file_id.size() <= 39 && target.file_id.front() >= '1' && target.file_id.front() <= '9' &&
            std::all_of(target.file_id.begin(), target.file_id.end(), [](char c) { return c >= '0' && c <= '9'; }), "plan_file_identity");
    std::string folded = target.relative;
    std::transform(folded.begin(), folded.end(), folded.begin(), [](char c) { return static_cast<char>(std::tolower(static_cast<unsigned char>(c))); });
    Require(paths.insert(folded).second, "duplicate_target"); chrome = chrome || target.relative == "chrome.exe";
    target.app_id = Unhex(lines[offset + 4]);
    for (size_t layer = 0; layer < 6; ++layer) {
      target.filters[layer] = ParseGuid(lines[offset + 5 + layer]);
      Require(keys.insert(lines[offset + 5 + layer]).second, "duplicate_object_guid");
    }
    plan.targets.push_back(std::move(target));
  }
  Require(chrome, "chrome_required");
  return plan;
}
Plan ReadPlan() {
  const auto directory = ModuleDirectory();
  const std::string run = Narrow(directory.filename().wstring());
  Require(run.starts_with("wfp-") && Nonce(run.substr(4)) && directory.parent_path().filename() == L"state" &&
          Nonce(Narrow(directory.parent_path().parent_path().filename().wstring())) &&
          directory.parent_path().parent_path().parent_path() == L"D:\\cm-browser-core-gate\\a439552780d64d54903e6a61a5c29647\\rust-harness", "controller_owned_directory");
  return ParsePlan(ReadPrivatePlan(directory / L"core-wfp.plan"), run.substr(4));
}
void RequireReader(const Plan& plan) {
  const auto actual = UserSid();
  PSID reader = nullptr;
  if (!ConvertStringSidToSidW(plan.reader_sid.c_str(), &reader)) throw Error{"reader_sid", GetLastError()};
  const bool matches = EqualSid(reader, const_cast<BYTE*>(actual.data()));
  LocalFree(reader);
  Require(matches, "exact_console_reader");
}
std::vector<Handle> VerifyTargets(const Plan& plan) {
  const auto core = plan.runtime / L"core";
  auto stage = OpenRegular(plan.runtime / L"core-stage.json", 8 * 1024 * 1024);
  Require(FileHash(stage.value) == plan.stage_sha256, "stage_manifest_hash");
  auto source = OpenRegular(L"D:\\cmcg-a439552780d64d54\\r\\target\\browser-engine\\w\\native-build-win\\runtime-receipt.json", 8 * 1024 * 1024);
  Require(FileHash(source.value) == plan.source_sha256, "real_core_source_receipt_hash");
  auto configuration = OpenRegular(plan.runtime / L"gate-config.txt", 4096);
  std::string contents(static_cast<size_t>(FileSize(configuration.value)), '\0'); DWORD received = 0;
  if (!ReadFile(configuration.value, contents.data(), static_cast<DWORD>(contents.size()), &received, nullptr))
    throw Error{"reader_configuration_read", GetLastError()};
  Require(received == contents.size(), "reader_configuration_complete");
  std::istringstream lines(contents); std::array<std::string, 5> fields{};
  for (auto& field : fields) Require(static_cast<bool>(std::getline(lines, field)), "reader_configuration_shape");
  std::string extra;
  Require(!std::getline(lines, extra) && fields[0] == "CM_BROWSER_GUI_GATE_V1" &&
          fields[1] == Narrow(plan.runtime.filename().wstring()) && fields[2] == Narrow(plan.reader_sid),
          "reader_configuration_binding");
  Ordinary(core);
  std::set<std::string> actual, expected;
  size_t inventory_count = 0;
  for (const auto& entry : std::filesystem::recursive_directory_iterator(core)) {
    Require(++inventory_count <= 20000, "bounded_core_inventory");
    Ordinary(entry.path());
    if (entry.is_directory()) continue;
    std::string name = Narrow(entry.path().lexically_relative(core).generic_wstring());
    std::string folded = name;
    std::transform(folded.begin(), folded.end(), folded.begin(), [](char c) { return static_cast<char>(std::tolower(static_cast<unsigned char>(c))); });
    if (folded.ends_with(".exe")) { Require(RelativeExecutable(name) && actual.insert(folded).second, "core_executable_inventory"); }
  }
  std::vector<Handle> files;
  for (const auto& target : plan.targets) {
    auto path = core / Wide(target.relative); path.make_preferred();
    auto file = OpenRegular(path, 4ULL * 1024 * 1024 * 1024);
    Require(FileSize(file.value) == target.bytes && FileId(file.value) == target.file_id &&
            FileHash(file.value) == target.sha256, "same_handle_core_integrity");
    Require(ApplicationId(path) == target.app_id, "canonical_core_application_id");
    std::string folded = target.relative;
    std::transform(folded.begin(), folded.end(), folded.begin(), [](char c) { return static_cast<char>(std::tolower(static_cast<unsigned char>(c))); });
    expected.insert(folded); files.push_back(std::move(file));
  }
  Require(actual == expected, "all_core_executables_protected");
  files.push_back(std::move(stage)); files.push_back(std::move(source)); files.push_back(std::move(configuration));
  return files;
}
std::wstring Label(const Plan& plan) { return L"CM Core WFP Gate " + Wide(plan.run); }

}  // namespace core_wfp
