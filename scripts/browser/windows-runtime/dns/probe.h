#pragma once

#include "common.h"
#include <evntcons.h>
#include <evntrace.h>

#include <atomic>
#include <condition_variable>
#include <memory>
#include <mutex>
#include <thread>

namespace dns_probe {

namespace safe = core_wfp;
inline constexpr GUID kProvider{0x1c95126e, 0x7eea, 0x49a9, {0xa3, 0xfe, 0xa3, 0x78, 0xb0, 0x3d, 0xdb, 0x4d}};
inline constexpr std::array<USHORT, 6> kEvents{3010, 3019, 3020, 3023, 8043, 8044};

struct Context {
  std::filesystem::path directory, executable;
  std::wstring name;
  std::string run, hash, file_id, app_id;
  GUID guid{};
  safe::Handle image;
  std::vector<safe::Handle> directory_locks;
};

struct Fixture {
  std::wstring mode, query, image;
  DWORD pid = 0, status = STILL_ACTIVE;
  unsigned long long creation = 0, exited = 0;
  bool forced = false;
  safe::Handle process, thread, job;
};

struct Observation {
  USHORT id;
  UCHAR version;
  DWORD client_pid, emitter_pid, thread_id;
  unsigned long long timestamp;
  GUID activity;
  std::wstring query;
};

struct State {
  std::mutex mutex;
  std::condition_variable changed;
  std::array<Fixture*, 2> fixtures{};
  std::vector<Observation> records;
  bool overflow = false;
};

struct Properties {
  EVENT_TRACE_PROPERTIES value{};
  wchar_t name[128]{};
  explicit Properties(const Context& context);
};

struct Trace {
  const Context& context;
  State& state;
  TRACEHANDLE session = 0, consumer = INVALID_PROCESSTRACE_HANDLE;
  bool created = false, enabled = false, cleaned = false, guid_match = false;
  ULONG close_error = 0, events_lost = 0, buffers_lost = 0;
  std::atomic<ULONG> process_exit{ERROR_SUCCESS};
  std::thread worker;
  Trace(const Context& context, State& state) : context(context), state(state) {}
  ~Trace();
  void Start();
  void Flush();
  void Close();
};

Context LoadContext();
unsigned long long FileTime(const FILETIME& value);
void Spawn(const Context& context, Fixture& fixture, State& state, size_t index);
void Wait(Fixture& fixture, State& state);
int Lookup(const Context& context, const std::wstring& mode);
void CALLBACK ReadEvent(EVENT_RECORD* record);
bool ReaderContract();
bool StopOwned(const Context& context, ULONG* events_lost, ULONG* buffers_lost);
std::string Quote(const std::wstring& value);
std::string Report(const Context& context, const State& state, const std::array<Fixture, 2>& fixtures,
                   const Trace& trace, bool passed, const char* error, DWORD code);

}  // namespace dns_probe
