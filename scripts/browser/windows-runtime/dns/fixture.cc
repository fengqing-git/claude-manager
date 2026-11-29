#include "probe.h"

#include <windns.h>
#include <ws2tcpip.h>
#include <algorithm>

namespace dns_probe {

unsigned long long FileTime(const FILETIME& value) {
  return (static_cast<unsigned long long>(value.dwHighDateTime) << 32) | value.dwLowDateTime;
}

namespace {

void Take(safe::Handle& target, safe::Handle&& source) {
  safe::Require(target.value == INVALID_HANDLE_VALUE, "fresh_fixture_handle");
  target.value = source.value; source.value = INVALID_HANDLE_VALUE;
}

std::wstring ImagePath(HANDLE process) {
  std::array<wchar_t, 32768> path{};
  DWORD size = static_cast<DWORD>(path.size());
  if (!QueryFullProcessImageNameW(process, 0, path.data(), &size)) throw safe::Error{"process_image", GetLastError()};
  return std::wstring(path.data(), size);
}

std::array<unsigned long long, 2> ProcessTimes(HANDLE process) {
  FILETIME created{}, exited{}, kernel{}, user{};
  if (!GetProcessTimes(process, &created, &exited, &kernel, &user))
    throw safe::Error{"fixture_times", GetLastError()};
  return {FileTime(created), FileTime(exited)};
}

}  // namespace

Context LoadContext() {
  Context context;
  context.directory = safe::ModuleDirectory();
  const std::filesystem::path base =
      LR"(D:\cm-browser-core-gate\a439552780d64d54903e6a61a5c29647\rust-harness\6b67a5674ab5433aa2e6f82eef6d1dec\state)";
  const std::string directory = safe::Narrow(context.directory.filename().wstring());
  safe::Require(_wcsicmp(context.directory.parent_path().c_str(), base.c_str()) == 0 &&
      directory.starts_with("dns-") && safe::Nonce(directory.substr(4)), "owned_dns_directory");
  context.run = directory.substr(4);
  context.name = L"CM-Browser-DNS-" + safe::Wide(context.run);
  const auto& run = context.run;
  context.guid = safe::ParseGuid(run.substr(0, 8) + "-" + run.substr(8, 4) + "-" + run.substr(12, 4) + "-" +
                                run.substr(16, 4) + "-" + run.substr(20));
  context.executable = context.directory / "dns-attribution.exe";
  safe::Require(_wcsicmp(ImagePath(GetCurrentProcess()).c_str(), context.executable.c_str()) == 0, "owned_dns_executable");
  for (auto path = context.directory; !path.empty();) {
    safe::Ordinary(path);
    safe::Handle lock(CreateFileW(path.c_str(), FILE_READ_ATTRIBUTES, FILE_SHARE_READ | FILE_SHARE_WRITE,
        nullptr, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT, nullptr));
    if (lock.value == INVALID_HANDLE_VALUE) throw safe::Error{"lock_dns_directory", GetLastError()};
    safe::Require(_wcsicmp(safe::CanonicalName(lock.value).c_str(), path.c_str()) == 0, "locked_directory_path");
    context.directory_locks.push_back(std::move(lock));
    const auto parent = path.parent_path(); if (parent == path) break; path = parent;
  }
  Take(context.image, safe::OpenRegular(context.executable, 4 * 1024 * 1024));
  context.hash = safe::FileHash(context.image.value);
  context.file_id = safe::FileId(context.image.value);
  const auto app_id = safe::ApplicationId(context.executable);
  context.app_id = safe::HexBytes(app_id.data(), app_id.size());
  return context;
}

void Spawn(const Context& context, Fixture& fixture, State& state, size_t index) {
  safe::Require(index < state.fixtures.size() && (fixture.mode == L"dns" || fixture.mode == L"gai"), "fixture_mode");
  fixture.query = (fixture.mode == L"dns" ? L"dq-" : L"ga-") + safe::Wide(context.run) + L".invalid";
  Take(fixture.job, safe::Handle(CreateJobObjectW(nullptr, nullptr)));
  JOBOBJECT_EXTENDED_LIMIT_INFORMATION limits{};
  limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
  if (!fixture.job.value || !SetInformationJobObject(fixture.job.value, JobObjectExtendedLimitInformation,
      &limits, sizeof(limits))) throw safe::Error{"fixture_job", GetLastError()};
  std::wstring command = L"\"" + context.executable.wstring() + L"\" --lookup " + fixture.mode;
  STARTUPINFOW startup{}; startup.cb = sizeof(startup);
  PROCESS_INFORMATION child{};
  if (!CreateProcessW(context.executable.c_str(), command.data(), nullptr, nullptr, FALSE,
      CREATE_SUSPENDED | CREATE_NO_WINDOW, nullptr, context.directory.c_str(), &startup, &child))
    throw safe::Error{"fixture_create", GetLastError()};
  Take(fixture.process, safe::Handle(child.hProcess)); Take(fixture.thread, safe::Handle(child.hThread));
  fixture.pid = child.dwProcessId;
  try {
    fixture.image = ImagePath(fixture.process.value);
    safe::Require(_wcsicmp(fixture.image.c_str(), context.executable.c_str()) == 0, "held_fixture_image");
    const auto times = ProcessTimes(fixture.process.value);
    fixture.creation = times[0]; fixture.exited = times[1];
    safe::Require(fixture.creation && fixture.exited == 0, "held_fixture_creation");
    if (!AssignProcessToJobObject(fixture.job.value, fixture.process.value)) throw safe::Error{"fixture_assign", GetLastError()};
    {
      std::lock_guard lock(state.mutex);
      state.fixtures[index] = &fixture;
    }
    if (ResumeThread(fixture.thread.value) == static_cast<DWORD>(-1)) throw safe::Error{"fixture_resume", GetLastError()};
  } catch (...) {
    TerminateProcess(fixture.process.value, 78);
    WaitForSingleObject(fixture.process.value, 10000);
    fixture.forced = true;
    throw;
  }
}

void Wait(Fixture& fixture, State& state) {
  const DWORD status = WaitForSingleObject(fixture.process.value, 20000);
  if (status != WAIT_OBJECT_0) {
    fixture.forced = true;
    TerminateJobObject(fixture.job.value, 78);
    WaitForSingleObject(fixture.process.value, 10000);
    throw safe::Error{"fixture_deadline", status == WAIT_TIMEOUT ? ERROR_TIMEOUT : GetLastError()};
  }
  if (!GetExitCodeProcess(fixture.process.value, &fixture.status)) throw safe::Error{"fixture_exit", GetLastError()};
  const auto times = ProcessTimes(fixture.process.value);
  safe::Require(times[0] == fixture.creation && times[1] >= fixture.creation, "fixture_exit_time");
  std::lock_guard lock(state.mutex);
  fixture.exited = times[1];
}

int Lookup(const Context& context, const std::wstring& mode) {
  safe::Require(mode == L"dns" || mode == L"gai", "lookup_mode");
  const std::wstring name = (mode == L"dns" ? L"dq-" : L"ga-") + safe::Wide(context.run) + L".invalid";
  if (mode == L"dns") {
    PDNS_RECORDW records = nullptr;
    const DNS_STATUS status = DnsQuery_W(name.c_str(), DNS_TYPE_A, DNS_QUERY_STANDARD, nullptr, &records, nullptr);
    if (records) DnsRecordListFree(records, DnsFreeRecordList);
    return status;
  }
  WSADATA data{};
  const int started = WSAStartup(MAKEWORD(2, 2), &data);
  if (started) return started;
  ADDRINFOW hints{}; hints.ai_family = AF_UNSPEC; hints.ai_socktype = SOCK_STREAM;
  PADDRINFOW result = nullptr;
  const int status = GetAddrInfoW(name.c_str(), nullptr, &hints, &result);
  if (result) FreeAddrInfoW(result);
  WSACleanup();
  return status;
}

}  // namespace dns_probe
