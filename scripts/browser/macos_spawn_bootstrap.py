"""macOS controlled-spawn edits to the private browser bootstrap."""

from macos_spawn_changes import once


def apply(path: str, source: str) -> str:
    if path == "chrome/common/cm_browser_mode.cc":
        source = once(source, '#include "build/build_config.h"', '''#include "build/build_config.h"
#if BUILDFLAG(IS_MAC)
#include "base/apple/bundle_locations.h"
#include "base/base_paths.h"
#include "base/path_service.h"
#include "base/process/cm_spawn_broker_mac.h"
#endif''')
        source = once(source, 'constexpr char kNetwork[] = "cm-browser-network-handle";', '''constexpr char kNetwork[] = "cm-browser-network-handle";
#if BUILDFLAG(IS_MAC)
constexpr char kSpawn[] = "cm-browser-spawn-handle";
#endif''')
        source = once(source, '''    command->RemoveSwitch(kNetwork);
    return true;''', '''    command->RemoveSwitch(kNetwork);
#if BUILDFLAG(IS_MAC)
    command->RemoveSwitch(kSpawn);
    if (!base::CmManagedParentPid()) {
      return false;
    }
#endif
    return true;''')
        source = once(source, '''    if (name != kControl && name != kNetwork && name != "user-data-dir") {''', '''#if BUILDFLAG(IS_MAC)
    if (name == kSpawn) {
      continue;
    }
#endif
    if (name != kControl && name != kNetwork && name != "user-data-dir") {''')
        source = once(source, '''  auto frame = ReadControlFrame(*control, base::Seconds(10));''', '''#if BUILDFLAG(IS_MAC)
  const std::string spawn_text = command->GetSwitchValueASCII(kSpawn);
  if (spawn_text == control_text || spawn_text == network_text) {
    return false;
  }
  auto spawn = AdoptConnectedEndpoint(spawn_text);
  base::FilePath executable;
  if (!base::PathService::Get(base::FILE_EXE, &executable)) {
    return false;
  }
  if (!spawn || !AreDifferentEndpoints(*spawn, *control) ||
      !AreDifferentEndpoints(*spawn, *network) ||
      !base::InitializeCmSpawnBroker(spawn->TakeFD(),
          base::apple::FrameworkBundlePath().Append("Helpers"),
          executable.BaseName().value() + " Helper")) {
    return false;
  }
#endif
  auto frame = ReadControlFrame(*control, base::Seconds(10));''')
        return once(source, '''  command->RemoveSwitch(kNetwork);
  command->AppendSwitchASCII("lang",''', '''  command->RemoveSwitch(kNetwork);
#if BUILDFLAG(IS_MAC)
  command->RemoveSwitch(kSpawn);
#endif
  command->AppendSwitchASCII("lang",''')
    raise ValueError(f"no edit for {path}")


PATHS = ("chrome/common/cm_browser_mode.cc",)
