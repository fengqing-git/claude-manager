#pragma once
#include "plan.h"

namespace core_wfp {

extern const std::array<GUID, 6> kLayers;
struct Engine {
  HANDLE value = nullptr;
  Engine();
  ~Engine() { if (value) FwpmEngineClose0(value); }
  Engine(const Engine&) = delete;
  Engine& operator=(const Engine&) = delete;
};
struct Transaction {
  HANDLE engine;
  bool committed = false;
  explicit Transaction(HANDLE value, bool readonly = false);
  ~Transaction() { if (!committed) FwpmTransactionAbort0(engine); }
  void Commit();
};
struct Status {
  bool sublayer = false;
  size_t filters = 0;
  UINT16 observed_weight = 0;
  std::vector<int> filter_weight_types;
  std::vector<std::string> filter_weight_values;
};
bool MatchesFilter(const FWPM_FILTER0& actual, const Plan& plan, const Target& target, size_t layer);
void VerifyReaderSecurity(const Plan& plan);
Status Inspect(HANDLE engine, const Plan& plan, bool check_collisions = true);
void Install(HANDLE engine, const Plan& plan);
void Remove(HANDLE engine, const Plan& plan);
void PrintStatus(const Status& status, const Plan& plan);

}  // namespace core_wfp
