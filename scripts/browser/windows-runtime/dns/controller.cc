#include "probe.h"

#include <algorithm>
#include <chrono>
#include <iostream>

namespace dns_probe {

int Run(const Context& context) {
  State state;
  std::array<Fixture, 2> fixtures;
  fixtures[0].mode = L"dns"; fixtures[1].mode = L"gai";
  Trace trace(context, state);
  const char* operation = nullptr;
  DWORD code = 0;
  bool passed = false;
  try {
    safe::Require(ReaderContract(), "reader_contract");
    trace.Start();
    for (size_t index = 0; index < fixtures.size(); ++index) {
      Spawn(context, fixtures[index], state, index);
      Wait(fixtures[index], state);
    }
    trace.Flush();
    {
      std::unique_lock lock(state.mutex);
      safe::Require(state.changed.wait_for(lock, std::chrono::seconds(5), [&] {
        return std::all_of(fixtures.begin(), fixtures.end(), [&](const auto& fixture) {
          return std::any_of(state.records.begin(), state.records.end(), [&](const auto& record) {
            return record.client_pid == fixture.pid && record.query == fixture.query;
          });
        });
      }), "missing_fixture_client_pid");
    }
    trace.Close();
    safe::Require(trace.cleaned && trace.events_lost == 0 && trace.buffers_lost == 0 &&
        trace.close_error == 0 && !state.overflow &&
        (trace.process_exit.load() == ERROR_SUCCESS || trace.process_exit.load() == ERROR_CANCELLED) &&
        safe::FileHash(context.image.value) == context.hash, "trace_or_image_cleanup");
    passed = true;
  } catch (const safe::Error& error) {
    operation = error.operation; code = error.code;
  } catch (...) {
    operation = "unexpected_native_error"; code = ERROR_INVALID_DATA;
  }
  try { trace.Close(); }
  catch (const safe::Error& error) { passed = false; operation = error.operation; code = error.code; }
  for (auto& fixture : fixtures) {
    if (fixture.process.value != INVALID_HANDLE_VALUE &&
        WaitForSingleObject(fixture.process.value, 0) == WAIT_TIMEOUT) {
      fixture.forced = true; passed = false;
      TerminateJobObject(fixture.job.value, 78);
      WaitForSingleObject(fixture.process.value, 10000);
    }
  }
  std::cout << Report(context, state, fixtures, trace, passed, operation, code) << '\n';
  return passed ? 0 : 1;
}

}  // namespace dns_probe

int wmain(int argc, wchar_t** argv) {
  try {
    const auto context = dns_probe::LoadContext();
    if (argc == 3 && std::wstring(argv[1]) == L"--lookup") return dns_probe::Lookup(context, argv[2]);
    if (argc == 2 && std::wstring(argv[1]) == L"--contract") {
      const bool passed = dns_probe::ReaderContract();
      std::cout << "{\"kind\":\"dns_attribution_reader_contract\",\"passed\":" << (passed ? "true" : "false")
                << ",\"cases\":7,\"trace_sessions_started\":0,\"dns_queries_issued\":0}\n";
      return passed ? 0 : 1;
    }
    if (argc == 2 && std::wstring(argv[1]) == L"--cleanup") {
      ULONG events = 0, buffers = 0;
      const bool clear = dns_probe::StopOwned(context, &events, &buffers);
      std::cout << "{\"kind\":\"exact_dns_session_cleanup\",\"clear\":" << (clear ? "true" : "false") << "}\n";
      return clear ? 0 : 1;
    }
    if (argc == 2 && std::wstring(argv[1]) == L"--run") return dns_probe::Run(context);
    return 64;
  } catch (const core_wfp::Error& error) {
    std::cout << "{\"passed\":false,\"operation\":\"" << error.operation << "\",\"native_error\":" << error.code << "}\n";
    return 1;
  } catch (...) {
    std::cout << "{\"passed\":false,\"operation\":\"unexpected_native_error\"}\n";
    return 1;
  }
}
