#pragma once
#include "common.h"

namespace core_wfp {

struct Target {
  std::string relative;
  std::string sha256;
  unsigned long long bytes = 0;
  std::string file_id;
  std::vector<BYTE> app_id;
  std::array<GUID, 6> filters{};
};
struct Plan {
  std::string run;
  std::filesystem::path runtime;
  std::string stage_sha256;
  std::string source_sha256;
  std::wstring reader_sid;
  GUID sublayer{};
  std::vector<Target> targets;
};

bool RelativeExecutable(const std::string& value);
Plan ParsePlan(const std::string& bytes, const std::string& expected_run);
Plan ReadPlan();
void RequireReader(const Plan& plan);
std::vector<Handle> VerifyTargets(const Plan& plan);
void RequireNoCoreProcesses(const Plan& plan);
std::wstring Label(const Plan& plan);

}  // namespace core_wfp
