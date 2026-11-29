#include "probe.h"

#include <sstream>

namespace dns_probe {

std::string Quote(const std::wstring& value) {
  std::string result = "\"";
  for (const auto character : safe::Narrow(value)) {
    safe::Require(character >= 32, "json_ascii");
    if (character == '\\' || character == '"') result += '\\';
    result += character;
  }
  return result + "\"";
}

std::string Report(const Context& context, const State& state, const std::array<Fixture, 2>& fixtures,
                   const Trace& trace, bool passed, const char* error, DWORD code) {
  std::ostringstream out;
  out << std::boolalpha << "{\"kind\":\"owned_windows_dns_client_attribution\",\"passed\":" << passed
      << ",\"core_runtime_gate\":\"not_run\",\"packet_containment\":\"not_verified\""
      << ",\"source_exe_sha256\":\"" << context.hash << "\",\"source_exe_file_id\":\"" << context.file_id
      << "\",\"source_app_id_kind\":\"image_derived_not_packet_observation\",\"source_app_id_hex\":\""
      << context.app_id << "\",\"session_name\":" << Quote(context.name) << ",\"session_guid\":\""
      << safe::GuidText(context.guid) << "\",\"trace_created\":" << trace.created
      << ",\"provider_enabled\":" << trace.enabled << ",\"session_guid_matched\":" << trace.guid_match
      << ",\"session_cleaned\":" << trace.cleaned << ",\"trace_log_file_used\":false"
      << ",\"events_lost\":" << trace.events_lost << ",\"buffers_lost\":" << trace.buffers_lost
      << ",\"consumer_close_error\":" << trace.close_error << ",\"process_trace_exit\":" << trace.process_exit.load()
      << ",\"own_record_overflow\":" << state.overflow << ",\"other_query_payloads_persisted\":false"
      << ",\"query_pointer_dereferenced\":false,\"fixtures\":[";
  bool comma = false;
  for (const auto& fixture : fixtures) {
    if (comma) out << ',';
    comma = true;
    out << "{\"mode\":" << Quote(fixture.mode) << ",\"query\":" << Quote(fixture.query)
        << ",\"pid\":" << fixture.pid << ",\"held_process_image\":" << Quote(fixture.image)
        << ",\"creation_filetime\":" << fixture.creation << ",\"exit_filetime\":" << fixture.exited
        << ",\"api_exit_status\":" << fixture.status << ",\"forced\":" << fixture.forced << '}';
  }
  out << "],\"observations\":[";
  comma = false;
  for (const auto& row : state.records) {
    if (comma) out << ',';
    comma = true;
    out << "{\"id\":" << row.id << ",\"version\":" << static_cast<unsigned>(row.version)
        << ",\"query\":" << Quote(row.query) << ",\"client_pid\":" << row.client_pid
        << ",\"emitter_pid\":" << row.emitter_pid << ",\"emitter_thread_id\":" << row.thread_id
        << ",\"event_filetime\":" << row.timestamp << ",\"activity_id\":\"" << safe::GuidText(row.activity)
        << "\",\"emitter_service_identity_verified\":false}";
  }
  out << "],\"error_operation\":" << (error ? Quote(safe::Wide(error)) : "null") << ",\"native_error\":" << code << '}';
  return out.str();
}

}  // namespace dns_probe
