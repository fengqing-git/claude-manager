#include "probe.h"

#include <algorithm>
#include <cstring>
#include <exception>

namespace dns_probe {

Properties::Properties(const Context& context) {
  safe::Require(context.name.size() < std::size(name), "session_name_bound");
  value.Wnode.BufferSize = sizeof(*this);
  value.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
  value.Wnode.Guid = context.guid;
  value.Wnode.ClientContext = 2;
  value.BufferSize = 64;
  value.MinimumBuffers = 4;
  value.MaximumBuffers = 16;
  value.LogFileMode = EVENT_TRACE_REAL_TIME_MODE | EVENT_TRACE_NO_PER_PROCESSOR_BUFFERING;
  value.FlushTimer = 1;
  value.LoggerNameOffset = offsetof(Properties, name);
  std::copy(context.name.begin(), context.name.end(), name);
}

namespace {

bool Inspect(const Context& context, Properties& properties) {
  properties.value.Wnode.Guid = GUID{};
  std::fill(std::begin(properties.name), std::end(properties.name), L'\0');
  const ULONG status = ControlTraceW(0, context.name.c_str(), &properties.value, EVENT_TRACE_CONTROL_QUERY);
  if (status == ERROR_WMI_INSTANCE_NOT_FOUND) return false;
  safe::Check(status, "query_own_session");
  const size_t offset = properties.value.LoggerNameOffset;
  safe::Require(offset >= sizeof(EVENT_TRACE_PROPERTIES) && offset % sizeof(wchar_t) == 0 &&
      offset + (context.name.size() + 1) * sizeof(wchar_t) <= sizeof(properties), "session_name_offset");
  const auto* name = reinterpret_cast<const wchar_t*>(reinterpret_cast<const BYTE*>(&properties) + offset);
  safe::Require(safe::Same(properties.value.Wnode.Guid, context.guid) &&
      std::wmemcmp(name, context.name.c_str(), context.name.size() + 1) == 0, "session_name_guid_scope");
  return true;
}

}  // namespace

bool StopOwned(const Context& context, ULONG* events_lost, ULONG* buffers_lost) {
  Properties properties(context);
  if (!Inspect(context, properties)) return true;
  safe::Check(ControlTraceW(0, context.name.c_str(), &properties.value, EVENT_TRACE_CONTROL_STOP), "stop_own_session");
  *events_lost = properties.value.EventsLost;
  *buffers_lost = properties.value.LogBuffersLost + properties.value.RealTimeBuffersLost;
  Properties after(context);
  safe::Require(!Inspect(context, after), "own_session_remaining");
  return true;
}

void Trace::Start() {
  Properties properties(context);
  safe::Check(StartTraceW(&session, context.name.c_str(), &properties.value), "start_own_session");
  created = true;
  Properties observed(context);
  safe::Require(Inspect(context, observed), "new_session_missing");
  guid_match = true;
  safe::Require(observed.value.LogFileNameOffset == 0 &&
      (observed.value.LogFileMode & EVENT_TRACE_REAL_TIME_MODE), "no_trace_log_file");
  EVENT_TRACE_LOGFILEW file{};
  file.LoggerName = const_cast<wchar_t*>(context.name.c_str());
  file.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
  file.EventRecordCallback = ReadEvent;
  file.Context = &state;
  consumer = OpenTraceW(&file);
  if (consumer == INVALID_PROCESSTRACE_HANDLE) throw safe::Error{"open_own_consumer", GetLastError()};
  worker = std::thread([this, current = consumer]() mutable {
    process_exit.store(ProcessTrace(&current, 1, nullptr, nullptr));
  });
  alignas(EVENT_FILTER_EVENT_ID)
  std::array<BYTE, sizeof(EVENT_FILTER_EVENT_ID) + (kEvents.size() - 1) * sizeof(USHORT)> storage{};
  auto* event_ids = reinterpret_cast<EVENT_FILTER_EVENT_ID*>(storage.data());
  event_ids->FilterIn = TRUE;
  event_ids->Count = static_cast<USHORT>(kEvents.size());
  std::copy(kEvents.begin(), kEvents.end(), event_ids->Events);
  EVENT_FILTER_DESCRIPTOR filter{};
  filter.Ptr = reinterpret_cast<ULONGLONG>(storage.data());
  filter.Size = static_cast<ULONG>(storage.size());
  filter.Type = EVENT_FILTER_TYPE_EVENT_ID;
  ENABLE_TRACE_PARAMETERS parameters{};
  parameters.Version = ENABLE_TRACE_PARAMETERS_VERSION_2;
  parameters.SourceId = context.guid;
  parameters.EnableFilterDesc = &filter;
  parameters.FilterDescCount = 1;
  safe::Check(EnableTraceEx2(session, &kProvider, EVENT_CONTROL_CODE_ENABLE_PROVIDER, TRACE_LEVEL_INFORMATION,
      0x8000000000000000ULL, 0, 5000, &parameters), "enable_exact_dns_events");
  enabled = true;
}

void Trace::Flush() {
  Properties properties(context);
  safe::Require(created && Inspect(context, properties), "flush_own_scope");
  safe::Check(ControlTraceW(0, context.name.c_str(), &properties.value, EVENT_TRACE_CONTROL_FLUSH), "flush_own_session");
}

void Trace::Close() {
  std::exception_ptr failure;
  try {
    if (created && !cleaned) cleaned = StopOwned(context, &events_lost, &buffers_lost);
  } catch (...) { failure = std::current_exception(); }
  if (consumer != INVALID_PROCESSTRACE_HANDLE) {
    const auto current = consumer;
    consumer = INVALID_PROCESSTRACE_HANDLE;
    const ULONG status = CloseTrace(current);
    if (status != ERROR_SUCCESS && status != ERROR_CTX_CLOSE_PENDING) close_error = status;
  }
  if (worker.joinable()) worker.join();
  if (failure) std::rethrow_exception(failure);
}

Trace::~Trace() {
  try { Close(); }
  catch (...) {
    if (consumer != INVALID_PROCESSTRACE_HANDLE) CloseTrace(consumer);
    if (worker.joinable()) worker.join();
  }
}

}  // namespace dns_probe
