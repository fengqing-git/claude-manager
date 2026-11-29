#include "probe.h"

#include <tdh.h>
#include <algorithm>
#include <cstring>
#include <limits>

namespace dns_probe {
namespace {

const wchar_t* NameField(const EVENT_DESCRIPTOR& descriptor) {
  switch (descriptor.Id) {
    case 3010: return descriptor.Version == 1 ? L"QueryName" : nullptr;
    case 3019:
    case 3020: return descriptor.Version == 1 || descriptor.Version == 2 ? L"QueryName" : nullptr;
    case 3023: return descriptor.Version == 0 ? L"Name" : nullptr;
    case 8043:
    case 8044: return descriptor.Version == 0 ? L"NameQuery" : nullptr;
    default: return nullptr;
  }
}

std::vector<BYTE> Property(EVENT_RECORD* event, const wchar_t* name, ULONG maximum) {
  PROPERTY_DATA_DESCRIPTOR field{};
  field.PropertyName = reinterpret_cast<ULONGLONG>(name);
  field.ArrayIndex = std::numeric_limits<ULONG>::max();
  ULONG bytes = 0;
  if (TdhGetPropertySize(event, 0, nullptr, 1, &field, &bytes) != ERROR_SUCCESS || !bytes || bytes > maximum) return {};
  std::vector<BYTE> data(bytes);
  if (TdhGetProperty(event, 0, nullptr, 1, &field, bytes, data.data()) != ERROR_SUCCESS) return {};
  return data;
}

std::wstring QueryName(EVENT_RECORD* event, const wchar_t* field) {
  const auto data = Property(event, field, 1024);
  if (data.size() < sizeof(wchar_t) || data.size() % sizeof(wchar_t)) return {};
  std::wstring value(data.size() / sizeof(wchar_t), L'\0');
  std::memcpy(value.data(), data.data(), data.size());
  if (value.back() != L'\0') return {};
  value.pop_back();
  if (value.empty() || value.find(L'\0') != std::wstring::npos) return {};
  if (value.back() == L'.') value.pop_back();
  return value;
}

}  // namespace

void CALLBACK ReadEvent(EVENT_RECORD* event) {
  if (!event || !event->UserContext || !event->UserData || event->UserDataLength > 4096 ||
      !safe::Same(event->EventHeader.ProviderId, kProvider)) return;
  const auto* field = NameField(event->EventHeader.EventDescriptor);
  if (!field) return;
  try {
    auto& state = *static_cast<State*>(event->UserContext);
    const auto query = QueryName(event, field);
    if (query.empty()) return;
    std::lock_guard lock(state.mutex);
    Fixture* selected = nullptr;
    for (auto* fixture : state.fixtures)
      if (fixture && fixture->pid && query == fixture->query) selected = fixture;
    if (!selected) return;
    const auto raw_pid = Property(event, L"ClientPID", sizeof(DWORD));
    DWORD client = 0;
    if (raw_pid.size() != sizeof(client)) return;
    std::memcpy(&client, raw_pid.data(), sizeof(client));
    const auto timestamp = static_cast<unsigned long long>(event->EventHeader.TimeStamp.QuadPart);
    FILETIME created{}, exited{}, kernel{}, user{};
    if (client != selected->pid || event->EventHeader.TimeStamp.QuadPart <= 0 || timestamp < selected->creation ||
        (selected->exited && timestamp > selected->exited) ||
        !GetProcessTimes(selected->process.value, &created, &exited, &kernel, &user) ||
        FileTime(created) != selected->creation || (FileTime(exited) && timestamp > FileTime(exited))) return;
    if (state.records.size() >= 32) { state.overflow = true; return; }
    state.records.push_back({event->EventHeader.EventDescriptor.Id, event->EventHeader.EventDescriptor.Version,
      client, event->EventHeader.ProcessId, event->EventHeader.ThreadId, timestamp,
      event->EventHeader.ActivityId, selected->query});
    state.changed.notify_all();
  } catch (...) {
  }
}

bool ReaderContract() {
  State state;
  Fixture own;
  own.pid = GetCurrentProcessId(); own.query = L"dq-0123456789abcdef0123456789abcdef.invalid";
  own.process.value = GetCurrentProcess();
  FILETIME created{}, exited{}, kernel{}, user{};
  if (!GetProcessTimes(own.process.value, &created, &exited, &kernel, &user)) return false;
  own.creation = FileTime(created);
  state.fixtures[0] = &own;
  const auto send = [&](const std::wstring& name, DWORD pid, UCHAR version, const GUID& provider,
                        unsigned long long timestamp) {
    std::vector<BYTE> data((name.size() + 1) * sizeof(wchar_t) + 4 * sizeof(DWORD) + sizeof(ULONGLONG));
    std::memcpy(data.data(), name.c_str(), (name.size() + 1) * sizeof(wchar_t));
    const DWORD fields[]{1, 0, 0, pid};
    std::memcpy(data.data() + (name.size() + 1) * sizeof(wchar_t), fields, sizeof(fields));
    const ULONGLONG ignored_pointer = 1;
    std::memcpy(data.data() + data.size() - sizeof(ignored_pointer), &ignored_pointer, sizeof(ignored_pointer));
    EVENT_RECORD event{};
    event.EventHeader.Size = sizeof(EVENT_HEADER);
    event.EventHeader.Flags = EVENT_HEADER_FLAG_64_BIT_HEADER;
    event.EventHeader.ProviderId = provider;
    event.EventHeader.EventDescriptor.Id = 3019;
    event.EventHeader.EventDescriptor.Version = version;
    event.EventHeader.EventDescriptor.Channel = 16;
    event.EventHeader.EventDescriptor.Level = TRACE_LEVEL_INFORMATION;
    event.EventHeader.EventDescriptor.Keyword = 0x8000000000000000ULL;
    event.EventHeader.TimeStamp.QuadPart = static_cast<LONGLONG>(timestamp);
    event.EventHeader.ProcessId = GetCurrentProcessId();
    event.UserDataLength = static_cast<USHORT>(data.size());
    event.UserData = data.data(); event.UserContext = &state;
    ReadEvent(&event);
  };
  send(L"other.invalid", own.pid, 2, kProvider, own.creation + 1);
  send(own.query, own.pid + 1, 2, kProvider, own.creation + 1);
  send(own.query, own.pid, 0, kProvider, own.creation + 1);
  send(own.query, own.pid, 2, GUID{}, own.creation + 1);
  send(own.query, own.pid, 2, kProvider, own.creation - 1);
  own.exited = own.creation + 10;
  send(own.query, own.pid, 2, kProvider, own.exited + 1);
  own.exited = 0;
  if (!state.records.empty()) return false;
  send(own.query + L".", own.pid, 2, kProvider, own.creation + 1);
  return state.records.size() == 1 && state.records[0].client_pid == own.pid &&
    state.records[0].query == own.query && !state.overflow;
}

}  // namespace dns_probe
