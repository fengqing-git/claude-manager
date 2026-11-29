#include "policy.h"

#include <sddl.h>

#include <cstring>
#include <iostream>
#include <sstream>

namespace core_wfp {

const std::array<GUID, 6> kLayers = {
    FWPM_LAYER_ALE_AUTH_CONNECT_V4, FWPM_LAYER_ALE_AUTH_CONNECT_V6,
    FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V4, FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V6,
    FWPM_LAYER_ALE_AUTH_LISTEN_V4, FWPM_LAYER_ALE_AUTH_LISTEN_V6};

Engine::Engine() {
  FWPM_SESSION0 session{};
  session.displayData.name = const_cast<wchar_t*>(L"CM Core WFP Gate");
  session.txnWaitTimeoutInMSec = 3000;
  Check(FwpmEngineOpen0(nullptr, RPC_C_AUTHN_WINNT, nullptr, &session, &value), "engine_open_nondynamic");
}
Transaction::Transaction(HANDLE value, bool readonly) : engine(value) {
  Check(FwpmTransactionBegin0(engine, readonly ? FWPM_TXN_READ_ONLY : 0), "transaction_begin");
}
void Transaction::Commit() { Check(FwpmTransactionCommit0(engine), "transaction_commit"); committed = true; }

namespace {

struct ReaderSecurity {
  PSECURITY_DESCRIPTOR value = nullptr;
  explicit ReaderSecurity(const Plan& plan) {
    std::wostringstream text;
    text << L"D:P(A;;GA;;;BA)(A;;GA;;;SY)(A;;0x" << std::hex << FWPM_ACTRL_READ << L";;;" << plan.reader_sid << L")";
    if (!ConvertStringSecurityDescriptorToSecurityDescriptorW(text.str().c_str(), SDDL_REVISION_1, &value, nullptr))
      throw Error{"object_reader_security", GetLastError()};
  }
  ~ReaderSecurity() { if (value) LocalFree(value); }
  ReaderSecurity(const ReaderSecurity&) = delete;
  ReaderSecurity& operator=(const ReaderSecurity&) = delete;
};

void ValidateReaderSecurity(PSECURITY_DESCRIPTOR descriptor, const Plan& plan) {
  BOOL present = FALSE, defaulted = FALSE; PACL acl = nullptr;
  if (!GetSecurityDescriptorDacl(descriptor, &present, &acl, &defaulted))
    throw Error{"reader_dacl", GetLastError()};
  SECURITY_DESCRIPTOR_CONTROL control = 0; DWORD revision = 0;
  if (!GetSecurityDescriptorControl(descriptor, &control, &revision))
    throw Error{"reader_dacl_control", GetLastError()};
  Require(present && !defaulted && acl && acl->AceCount == 3 && (control & SE_DACL_PROTECTED), "reader_dacl_shape");
  for (DWORD index = 0; index < 3; ++index) {
    void* raw = nullptr;
    if (!GetAce(acl, index, &raw)) throw Error{"reader_dacl_ace", GetLastError()};
    const auto* ace = static_cast<const ACCESS_ALLOWED_ACE*>(raw);
    Require(ace->Header.AceType == ACCESS_ALLOWED_ACE_TYPE && ace->Header.AceFlags == 0 &&
            ace->Mask == (index == 2 ? FWPM_ACTRL_READ : GENERIC_ALL), "reader_dacl_rights");
    PSID expected = nullptr;
    const wchar_t* sid = index == 0 ? L"S-1-5-32-544" : index == 1 ? L"S-1-5-18" : plan.reader_sid.c_str();
    if (!ConvertStringSidToSidW(sid, &expected)) throw Error{"reader_dacl_sid", GetLastError()};
    const bool same = EqualSid(expected, const_cast<DWORD*>(&ace->SidStart));
    LocalFree(expected);
    Require(same, "reader_dacl_identity");
  }
}

void NoForeignKind(HANDLE engine, const GUID& key, bool sublayer) {
  FWPM_PROVIDER0* provider = nullptr;
  DWORD status = FwpmProviderGetByKey0(engine, &key, &provider);
  if (status == ERROR_SUCCESS) { FwpmFreeMemory0(reinterpret_cast<void**>(&provider)); throw Error{"provider_guid_collision", ERROR_ALREADY_EXISTS}; }
  if (status != static_cast<DWORD>(FWP_E_PROVIDER_NOT_FOUND)) Check(status, "provider_collision_query");
  FWPM_LAYER0* layer = nullptr;
  status = FwpmLayerGetByKey0(engine, &key, &layer);
  if (status == ERROR_SUCCESS) { FwpmFreeMemory0(reinterpret_cast<void**>(&layer)); throw Error{"layer_guid_collision", ERROR_ALREADY_EXISTS}; }
  if (status != static_cast<DWORD>(FWP_E_LAYER_NOT_FOUND)) Check(status, "layer_collision_query");
  FWPM_CALLOUT0* callout = nullptr;
  status = FwpmCalloutGetByKey0(engine, &key, &callout);
  if (status == ERROR_SUCCESS) { FwpmFreeMemory0(reinterpret_cast<void**>(&callout)); throw Error{"callout_guid_collision", ERROR_ALREADY_EXISTS}; }
  if (status != static_cast<DWORD>(FWP_E_CALLOUT_NOT_FOUND)) Check(status, "callout_collision_query");
  if (sublayer) {
    FWPM_FILTER0* filter = nullptr;
    status = FwpmFilterGetByKey0(engine, &key, &filter);
    if (status == ERROR_SUCCESS) { FwpmFreeMemory0(reinterpret_cast<void**>(&filter)); throw Error{"filter_kind_collision", ERROR_ALREADY_EXISTS}; }
    if (status != static_cast<DWORD>(FWP_E_FILTER_NOT_FOUND)) Check(status, "filter_collision_query");
  } else {
    FWPM_SUBLAYER0* pointer = nullptr;
    status = FwpmSubLayerGetByKey0(engine, &key, &pointer);
    if (status == ERROR_SUCCESS) { FwpmFreeMemory0(reinterpret_cast<void**>(&pointer)); throw Error{"sublayer_kind_collision", ERROR_ALREADY_EXISTS}; }
    if (status != static_cast<DWORD>(FWP_E_SUBLAYER_NOT_FOUND)) Check(status, "sublayer_collision_query");
  }
}
bool InspectSublayer(HANDLE engine, const Plan& plan, UINT16& observed_weight, bool check_collisions = true) {
  if (check_collisions) NoForeignKind(engine, plan.sublayer, true);
  FWPM_SUBLAYER0* pointer = nullptr;
  const DWORD status = FwpmSubLayerGetByKey0(engine, &plan.sublayer, &pointer);
  if (status == static_cast<DWORD>(FWP_E_SUBLAYER_NOT_FOUND)) return false;
  Check(status, "sublayer_get");
  const std::wstring name = Label(plan), description = L"stage=" + Wide(plan.stage_sha256);
  const bool valid = pointer && Same(pointer->subLayerKey, plan.sublayer) &&
      pointer->flags == FWPM_SUBLAYER_FLAG_PERSISTENT && pointer->providerKey == nullptr && pointer->providerData.size == 0 &&
      pointer->displayData.name && name == pointer->displayData.name &&
      pointer->displayData.description && description == pointer->displayData.description;
  if (pointer) observed_weight = pointer->weight;
  FwpmFreeMemory0(reinterpret_cast<void**>(&pointer));
  Require(valid, "sublayer_scope_mismatch");
  return true;
}
bool InspectFilter(HANDLE engine, const Plan& plan, const Target& target, size_t layer, Status* observed = nullptr,
                   bool check_collisions = true) {
  if (check_collisions) NoForeignKind(engine, target.filters[layer], false);
  FWPM_FILTER0* pointer = nullptr;
  const DWORD status = FwpmFilterGetByKey0(engine, &target.filters[layer], &pointer);
  if (status == static_cast<DWORD>(FWP_E_FILTER_NOT_FOUND)) return false;
  Check(status, "filter_get");
  const bool valid = pointer && MatchesFilter(*pointer, plan, target, layer);
  if (valid && observed) {
    observed->filter_weight_types.push_back(static_cast<int>(pointer->weight.type));
    observed->filter_weight_values.push_back(pointer->weight.type == FWP_UINT64 && pointer->weight.uint64 ?
        std::to_string(*pointer->weight.uint64) : "unrepresented");
  }
  FwpmFreeMemory0(reinterpret_cast<void**>(&pointer));
  Require(valid, "filter_scope_mismatch");
  return true;
}

}  // namespace

void VerifyReaderSecurity(const Plan& plan) {
  ReaderSecurity security(plan);
  ValidateReaderSecurity(security.value, plan);
}

bool MatchesFilter(const FWPM_FILTER0& actual, const Plan& plan, const Target& target, size_t layer) {
  if (layer >= kLayers.size()) return false;
  const UINT32 allowed_flags = FWPM_FILTER_FLAG_PERSISTENT | FWPM_FILTER_FLAG_INDEXED;
  const auto name = Label(plan), description = L"stage=" + Wide(plan.stage_sha256);
  bool valid = Same(actual.filterKey, target.filters[layer]) &&
      (actual.flags & FWPM_FILTER_FLAG_PERSISTENT) && !(actual.flags & ~allowed_flags) &&
      actual.providerKey == nullptr && Same(actual.layerKey, kLayers[layer]) &&
      Same(actual.subLayerKey, plan.sublayer) && actual.action.type == FWP_ACTION_BLOCK &&
      actual.numFilterConditions == 1 && actual.filterCondition && actual.rawContext == 0 &&
      actual.providerData.size == 0 && actual.reserved == nullptr &&
      actual.displayData.name && name == actual.displayData.name && actual.displayData.description &&
      description == actual.displayData.description;
  if (!valid) return false;
  const auto& condition = actual.filterCondition[0];
  const auto* blob = condition.conditionValue.byteBlob;
  return Same(condition.fieldKey, FWPM_CONDITION_ALE_APP_ID) && condition.matchType == FWP_MATCH_EQUAL &&
      condition.conditionValue.type == FWP_BYTE_BLOB_TYPE && blob && blob->data &&
      blob->size == target.app_id.size() && std::memcmp(blob->data, target.app_id.data(), blob->size) == 0;
}
Status Inspect(HANDLE engine, const Plan& plan, bool check_collisions) {
  Status result;
  result.sublayer = InspectSublayer(engine, plan, result.observed_weight, check_collisions);
  for (const auto& target : plan.targets)
    for (size_t layer = 0; layer < 6; ++layer)
      result.filters += InspectFilter(engine, plan, target, layer, &result, check_collisions) ? 1 : 0;
  Require(result.sublayer || result.filters == 0, "filters_without_owned_sublayer");
  return result;
}
void Install(HANDLE engine, const Plan& plan) {
  Transaction transaction(engine);
  const auto before = Inspect(engine, plan);
  Require(!before.sublayer && before.filters == 0, "fresh_rule_keys_required");
  const std::wstring name = Label(plan), description = L"stage=" + Wide(plan.stage_sha256);
  ReaderSecurity security(plan);
  ValidateReaderSecurity(security.value, plan);
  FWPM_SUBLAYER0 sublayer{};
  sublayer.subLayerKey = plan.sublayer; sublayer.flags = FWPM_SUBLAYER_FLAG_PERSISTENT; sublayer.weight = 0x7fff;
  sublayer.displayData.name = const_cast<wchar_t*>(name.c_str());
  sublayer.displayData.description = const_cast<wchar_t*>(description.c_str());
  Check(FwpmSubLayerAdd0(engine, &sublayer, security.value), "sublayer_add");
  for (const auto& target : plan.targets) {
    FWP_BYTE_BLOB app{static_cast<UINT32>(target.app_id.size()), const_cast<BYTE*>(target.app_id.data())};
    for (size_t layer = 0; layer < 6; ++layer) {
      FWPM_FILTER_CONDITION0 condition{};
      condition.fieldKey = FWPM_CONDITION_ALE_APP_ID; condition.matchType = FWP_MATCH_EQUAL;
      condition.conditionValue.type = FWP_BYTE_BLOB_TYPE; condition.conditionValue.byteBlob = &app;
      UINT64 weight = 1;
      FWPM_FILTER0 filter{};
      filter.filterKey = target.filters[layer]; filter.flags = FWPM_FILTER_FLAG_PERSISTENT;
      filter.displayData.name = const_cast<wchar_t*>(name.c_str()); filter.displayData.description = const_cast<wchar_t*>(description.c_str());
      filter.layerKey = kLayers[layer]; filter.subLayerKey = plan.sublayer;
      filter.weight.type = FWP_UINT64; filter.weight.uint64 = &weight;
      filter.numFilterConditions = 1; filter.filterCondition = &condition; filter.action.type = FWP_ACTION_BLOCK;
      Check(FwpmFilterAdd0(engine, &filter, security.value, nullptr), "filter_add");
    }
  }
  const auto added = Inspect(engine, plan);
  Require(added.sublayer && added.filters == plan.targets.size() * 6, "transaction_complete_readback");
  transaction.Commit();
}
void Remove(HANDLE engine, const Plan& plan) {
  Transaction transaction(engine);
  Inspect(engine, plan);
  for (const auto& target : plan.targets)
    for (size_t layer = 0; layer < 6; ++layer)
      if (InspectFilter(engine, plan, target, layer)) Check(FwpmFilterDeleteByKey0(engine, &target.filters[layer]), "owned_filter_delete");
  UINT16 weight = 0;
  if (InspectSublayer(engine, plan, weight)) Check(FwpmSubLayerDeleteByKey0(engine, &plan.sublayer), "owned_sublayer_delete");
  transaction.Commit();
}
void PrintStatus(const Status& status, const Plan& plan) {
  std::cout << "{\"kind\":\"exact_core_wfp_status\",\"run_id\":\"" << plan.run << "\",\"targets\":" << plan.targets.size()
            << ",\"reader_sid\":\"" << Narrow(plan.reader_sid) << '"'
            << ",\"filters\":" << status.filters << ",\"expected_filters\":" << plan.targets.size() * 6
            << ",\"sublayer_present\":" << (status.sublayer ? "true" : "false")
            << ",\"observed_sublayer_weight\":" << status.observed_weight
            << ",\"persistent_policy\":true,\"dynamic_session\":false,\"scope_verified\":true"
            << ",\"all_filters_persistent_and_exact_app_id\":"
            << (status.sublayer && status.filters == plan.targets.size() * 6 ? "true" : "false")
            << ",\"filter_weight_types\":[";
  for (size_t index = 0; index < status.filter_weight_types.size(); ++index) {
    if (index) std::cout << ',';
    std::cout << status.filter_weight_types[index];
  }
  std::cout << "],\"filter_weight_values\":[";
  for (size_t index = 0; index < status.filter_weight_values.size(); ++index) {
    if (index) std::cout << ',';
    std::cout << '"' << status.filter_weight_values[index] << '"';
  }
  std::cout << "]}" << std::endl;
}

}  // namespace core_wfp
