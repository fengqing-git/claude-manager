"""Small, checked edits to pinned Chromium's macOS process paths."""


def once(source: str, before: str, after: str) -> str:
    if source.count(before) != 1:
        raise ValueError(f"expected exactly one anchor: {before[:100]!r}")
    return source.replace(before, after, 1)


def apply(path: str, source: str) -> str:
    if path == "base/BUILD.gn":
        source = once(source, '      "process/kill_mac.cc",\n      "process/launch_mac.cc",', '''      "process/kill_mac.cc",
      "process/cm_spawn_broker_mac.cc",
      "process/cm_spawn_broker_mac.h",
      "process/cm_spawn_transport_mac.cc",
      "process/cm_spawn_transport_mac.h",
      "process/launch_mac.cc",''')
        return source + '''
if (is_mac) {
  test("cm_spawn_broker_unittests") {
    sources = [ "process/cm_spawn_broker_mac_unittest.cc" ]
    deps = [
      ":base",
      "//base/test:run_all_unittests",
      "//base/test:test_support",
      "//testing/gtest",
    ]
  }
}
'''
    if path == "base/process/launch_mac.cc":
        source = once(source, '#include "base/apple/mach_port_rendezvous_mac.h"',
                      '#include "base/apple/mach_port_rendezvous_mac.h"\n#include "base/process/cm_spawn_broker_mac.h"')
        source = once(source, '    rv = posix_spawnp(\n', '''#if BUILDFLAG(IS_MAC)
    if (IsCmControlledProcess()) {
      std::vector<const char*> broker_environment;
      if (owned_environ.empty()) {
        broker_environment.assign(new_environ.begin(), new_environ.end());
      } else {
        for (const char* value : owned_environ) {
          if (!value) {
            break;
          }
          broker_environment.push_back(value);
        }
      }
      auto child = CmBrokerLaunch(argv, options, broker_environment);
      rv = child ? 0 : EPERM;
      pid = child ? child->pid : -1;
    } else
#endif
    {
    rv = posix_spawnp(
''')
        source = once(source, '                              : owned_environ.data());',
                      '                              : owned_environ.data());\n    }')
        return once(source, '    pid_t ret = HANDLE_EINTR(waitpid(pid, nullptr, 0));', '''#if BUILDFLAG(IS_MAC)
    if (IsCmControlledProcess()) {
      Process child(pid);
      return child.WaitForExit(nullptr) ? std::move(child) : Process();
    }
#endif
    pid_t ret = HANDLE_EINTR(waitpid(pid, nullptr, 0));''')
    if path == "base/process/process.h":
        return source
    if path == "base/process/process_posix.cc":
        source = once(source, '#include "base/process/process.h"', '''#include "base/process/process.h"
#if BUILDFLAG(IS_MAC)
#include "base/process/cm_spawn_broker_mac.h"
#endif''')
        source = once(source, 'bool Process::TerminateInternal(int exit_code, bool wait) const {', '''bool Process::TerminateInternal(int exit_code, bool wait) const {
#if BUILDFLAG(IS_MAC)
  if (IsCmControlledProcess() && !is_current()) {
    return CmBrokerTerminate(process_, CmBrokerToken(process_),
        !wait && exit_code == Process::kResultCodeKilledBadMessage, wait);
  }
#endif''')
        return once(source, '  DCHECK_GE(timeout, TimeDelta());', '''  DCHECK_GE(timeout, TimeDelta());
#if BUILDFLAG(IS_MAC)
  if (IsCmControlledProcess() && !is_current()) {
    return CmBrokerWait(handle, CmBrokerToken(handle), timeout, exit_code);
  }
#endif''')
    if path == "base/process/kill_posix.cc":
        source = once(source, '#include "base/process/kill.h"', '''#include "base/process/kill.h"
#if BUILDFLAG(IS_MAC)
#include "base/process/cm_spawn_broker_mac.h"
#endif''')
        source = once(source, '  DCHECK(exit_code);', '''  DCHECK(exit_code);
#if BUILDFLAG(IS_MAC)
  if (IsCmControlledProcess()) {
    const std::string token = CmBrokerToken(handle);
    if (can_block && !CmBrokerWait(handle, token, TimeDelta::Max(), nullptr)) {
      *exit_code = -1;
      return TERMINATION_STATUS_ABNORMAL_TERMINATION;
    }
    auto result = CmBrokerQuery(handle, token);
    *exit_code = 0;
    if (!result) {
      *exit_code = -1;
      return TERMINATION_STATUS_ABNORMAL_TERMINATION;
    }
    if (result->running) {
      return TERMINATION_STATUS_STILL_RUNNING;
    }
    if (result->signal) {
      *exit_code = *result->signal;
      return (*result->signal == SIGTERM || *result->signal == SIGKILL ||
              *result->signal == SIGINT) ? TERMINATION_STATUS_PROCESS_WAS_KILLED
                                        : TERMINATION_STATUS_PROCESS_CRASHED;
    }
    *exit_code = result->exit_code.value_or(-1) << 8;
    return result->exit_code == 0 ? TERMINATION_STATUS_NORMAL_TERMINATION
                                 : TERMINATION_STATUS_ABNORMAL_TERMINATION;
  }
#endif''')
        return once(source, '  bool result = kill(handle, SIGKILL) == 0;', '''#if BUILDFLAG(IS_MAC)
  if (IsCmControlledProcess()) {
    if (!CmBrokerTerminate(handle, CmBrokerToken(handle), true, true)) {
      *exit_code = -1;
      return TERMINATION_STATUS_ABNORMAL_TERMINATION;
    }
    return GetTerminationStatusImpl(handle, false, exit_code);
  }
#endif
  bool result = kill(handle, SIGKILL) == 0;''')
    if path == "base/process/kill_mac.cc":
        source = once(source, '#include "base/process/kill.h"', '''#include "base/process/kill.h"
#if BUILDFLAG(IS_MAC)
#include "base/process/cm_spawn_broker_mac.h"
#endif''')
        return once(source, '  DCHECK_GT(timeout, 0);', '''  DCHECK_GT(timeout, 0);
#if BUILDFLAG(IS_MAC)
  if (IsCmControlledProcess()) {
    const std::string token = CmBrokerToken(child);
    if (!CmBrokerWait(child, token, Seconds(timeout), nullptr)) {
      CmBrokerTerminate(child, token, true, true);
    }
    return;
  }
#endif''')
    if path == "base/apple/mach_port_rendezvous_mac.cc":
        source = once(source, '#include "base/no_destructor.h"',
                      '#include "base/no_destructor.h"\n#include "base/process/cm_spawn_broker_mac.h"')
        return once(source, '  return StringPrintf(kBootstrapNameFormat, apple::BaseBundleID(), getppid());', '''  auto parent = CmManagedParentPid();
  if (IsCmControlledProcess() && !IsCmSpawnBrokerEnabled() && !parent) {
    return {};
  }
  return StringPrintf(kBootstrapNameFormat, apple::BaseBundleID(),
                      parent.value_or(getppid()));''')
    if path == "base/mac/launch_application.mm":
        source = once(source, '#include "base/types/expected.h"',
                      '#include "base/types/expected.h"\n#include "base/process/cm_spawn_broker_mac.h"')
        return once(source, '  __block LaunchApplicationCallback callback_block_access =', '''  if (IsCmControlledProcess()) {
    __block LaunchApplicationCallback rejected = std::move(callback);
    dispatch_async(dispatch_get_main_queue(), ^{
      std::move(rejected).Run(nil, [NSError errorWithDomain:NSCocoaErrorDomain
                                                    code:NSFeatureUnsupportedError
                                                userInfo:nil]);
    });
    return;
  }
  __block LaunchApplicationCallback callback_block_access =''')
    raise ValueError(f"no edit for {path}")


PATHS = (
    "base/BUILD.gn",
    "base/process/launch_mac.cc",
    "base/process/process.h",
    "base/process/process_posix.cc",
    "base/process/kill_posix.cc",
    "base/process/kill_mac.cc",
    "base/apple/mach_port_rendezvous_mac.cc",
    "base/mac/launch_application.mm",
)
