#include "policy.h"
#include "probe.h"

#include <iostream>
#include <sstream>

namespace core_wfp {
namespace {

std::string Text(const Plan& plan) {
  const auto& target = plan.targets[0];
  std::ostringstream output;
  output << "CM_CORE_WFP_V2\n" << plan.run << '\n' << Narrow(plan.runtime.wstring()) << '\n'
         << plan.stage_sha256 << '\n' << plan.source_sha256 << '\n' << GuidText(plan.sublayer) << "\n1\n"
         << Narrow(plan.reader_sid) << '\n'
         << target.relative << '\n' << target.sha256 << '\n' << target.bytes << '\n' << target.file_id << '\n'
         << HexBytes(target.app_id.data(), target.app_id.size()) << '\n';
  for (const auto& key : target.filters) output << GuidText(key) << '\n';
  return output.str();
}
void Rejected(const std::string& text, const std::string& run) {
  bool rejected = false;
  try { ParsePlan(text, run); } catch (...) { rejected = true; }
  Require(rejected, "self_test_plan_rejection");
}

}  // namespace

void SelfTest() {
  const auto program = ModuleDirectory() / L"wfp-controller.exe";
  auto file = OpenRegular(program, 4ULL * 1024 * 1024 * 1024);
  const auto app = ApplicationId(program);
  Plan plan;
  plan.run = "0123456789abcdef0123456789abcdef";
  plan.runtime = L"D:\\cm-browser-runtime-gate\\fedcba9876543210fedcba9876543210";
  plan.stage_sha256 = std::string(64, 'a'); plan.source_sha256 = std::string(64, 'b'); plan.sublayer = FreshGuid();
  plan.reader_sid = L"S-1-5-21-1-2-3-1000";
  Target target; target.relative = "chrome.exe"; target.sha256 = std::string(64, 'c');
  target.bytes = 1; target.file_id = "1"; target.app_id = app;
  for (auto& key : target.filters) key = FreshGuid();
  plan.targets.push_back(target);
  const auto parsed = ParsePlan(Text(plan), plan.run);
  Require(parsed.targets.size() == 1 && parsed.targets[0].app_id == app, "self_test_plan_positive");
  VerifyReaderSecurity(plan);
  auto bad = plan; bad.targets[0].relative = "../chrome.exe"; Rejected(Text(bad), plan.run);
  bad = plan; bad.targets[0].relative = "cm-browser-gate-harness.exe"; Rejected(Text(bad), plan.run);
  bad = plan; bad.targets[0].filters[1] = bad.targets[0].filters[0]; Rejected(Text(bad), plan.run);
  bad = plan; bad.targets[0].filters[0] = bad.sublayer; Rejected(Text(bad), plan.run);
  bad = plan; bad.runtime = L"D:\\ExistingApp"; Rejected(Text(bad), plan.run);
  bad = plan; bad.reader_sid = L"S-1-1-0"; Rejected(Text(bad), plan.run);
  bad = plan; bad.reader_sid = L"S-1-5-21-01-2-3-1000"; Rejected(Text(bad), plan.run);
  Rejected(Text(plan), "ffffffffffffffffffffffffffffffff");
  const auto name = Label(plan), description = L"stage=" + Wide(plan.stage_sha256);
  FWP_BYTE_BLOB blob{static_cast<UINT32>(app.size()), const_cast<BYTE*>(app.data())};
  FWPM_FILTER_CONDITION0 condition{};
  condition.fieldKey = FWPM_CONDITION_ALE_APP_ID; condition.matchType = FWP_MATCH_EQUAL;
  condition.conditionValue.type = FWP_BYTE_BLOB_TYPE; condition.conditionValue.byteBlob = &blob;
  FWPM_FILTER0 filter{};
  filter.filterKey = target.filters[0]; filter.layerKey = kLayers[0]; filter.subLayerKey = plan.sublayer;
  filter.flags = FWPM_FILTER_FLAG_PERSISTENT; filter.action.type = FWP_ACTION_BLOCK;
  filter.displayData.name = const_cast<wchar_t*>(name.c_str()); filter.displayData.description = const_cast<wchar_t*>(description.c_str());
  filter.numFilterConditions = 1; filter.filterCondition = &condition;
  Require(MatchesFilter(filter, plan, target, 0), "self_test_filter_positive");
  filter.flags |= FWPM_FILTER_FLAG_DISABLED;
  Require(!MatchesFilter(filter, plan, target, 0), "self_test_disabled"); filter.flags = FWPM_FILTER_FLAG_PERSISTENT;
  filter.providerData.size = 1;
  Require(!MatchesFilter(filter, plan, target, 0), "self_test_provider_data"); filter.providerData.size = 0;
  filter.reserved = &plan.sublayer;
  Require(!MatchesFilter(filter, plan, target, 0), "self_test_reserved"); filter.reserved = nullptr;
  filter.numFilterConditions = 2;
  Require(!MatchesFilter(filter, plan, target, 0), "self_test_extra_condition"); filter.numFilterConditions = 1;
  condition.matchType = FWP_MATCH_NOT_EQUAL;
  Require(!MatchesFilter(filter, plan, target, 0), "self_test_wrong_match"); condition.matchType = FWP_MATCH_EQUAL;
  filter.layerKey = kLayers[1];
  Require(!MatchesFilter(filter, plan, target, 0), "self_test_wrong_layer"); filter.layerKey = kLayers[0];
  Engine engine;
  {
    Transaction transaction(engine.value, true);
    const auto status = Inspect(engine.value, plan);
    Require(!status.sublayer && !status.filters, "self_test_fresh_keys_absent");
    transaction.Commit();
  }
  {
    Transaction transaction(engine.value, true);
    const auto status = Inspect(engine.value, plan);
    Require(!status.sublayer && !status.filters, "self_test_readonly_abort");
  }
  std::cout << "{\"kind\":\"read_only_core_wfp_self_test\",\"passed\":true,\"plan_cases\":9,\"filter_cases\":7"
            << ",\"real_app_id\":true,\"file_sha256\":\"" << FileHash(file.value) << "\",\"file_id\":\""
            << FileId(file.value) << "\",\"file_bytes\":" << FileSize(file.value)
            << ",\"engine_dynamic\":false,\"new_wfp_objects\":0,\"read_only_inspection\":true"
            << ",\"per_object_reader_acl\":true,\"core_runtime_gate\":\"not_run\"}" << std::endl;
}

}  // namespace core_wfp
