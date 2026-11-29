#include "policy.h"
#include "probe.h"

#include <array>
#include <iostream>

namespace {

std::string ReadInspectionPlan() {
  std::string value;
  std::array<char, 8192> block{};
  while (std::cin) {
    std::cin.read(block.data(), static_cast<std::streamsize>(block.size()));
    value.append(block.data(), static_cast<size_t>(std::cin.gcount()));
    core_wfp::Require(value.size() <= 1024 * 1024, "inspection_plan_bound");
  }
  core_wfp::Require(std::cin.eof(), "inspection_plan_input");
  return value;
}

}  // namespace

int wmain(int argc, wchar_t** argv) {
  using namespace core_wfp;
  SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
  if (argc != 2 && argc != 3) return 64;
  const std::wstring action(argv[1]);
  try {
    if (action == L"inspect") {
      Require(argc == 3, "inspection_arguments");
      const auto plan = ParsePlan(ReadInspectionPlan(), Narrow(argv[2]));
      RequireReader(plan);
      Engine engine;
      const auto status = Inspect(engine.value, plan, false);
      Require(status.sublayer && status.filters == plan.targets.size() * 6, "expected_exact_block");
      PrintStatus(status, plan);
      return 0;
    }
    Require(argc == 2, "controller_arguments");
    if (action == L"self-test") { SelfTest(); return 0; }
    if (action != L"install" && action != L"install-crash" && action != L"remove" && action != L"status" &&
        action != L"status-clear" && action != L"status-blocked") return 64;
    const auto plan = ReadPlan();
    const auto files = VerifyTargets(plan);
    Engine engine;
    if (action == L"install" || action == L"install-crash") Install(engine.value, plan);
    else if (action == L"remove") { RequireNoCoreProcesses(plan); Remove(engine.value, plan); }
    Status status;
    {
      Transaction transaction(engine.value, true);
      status = Inspect(engine.value, plan);
      transaction.Commit();
    }
    PrintStatus(status, plan);
    if (action == L"status-clear") Require(!status.sublayer && status.filters == 0, "expected_clear");
    if (action == L"status-blocked" || action == L"install" || action == L"install-crash")
      Require(status.sublayer && status.filters == plan.targets.size() * 6, "expected_exact_block");
    if (action == L"install-crash") { TerminateProcess(GetCurrentProcess(), 77); return 77; }
    return 0;
  } catch (const Error& error) {
    std::cout << "{\"kind\":\"core_wfp_error\",\"operation\":\"" << error.operation
              << "\",\"windows_error\":" << error.code << "}" << std::endl;
  } catch (...) {
    std::cout << "{\"kind\":\"core_wfp_error\",\"operation\":\"exception\",\"windows_error\":13}" << std::endl;
  }
  return 1;
}
