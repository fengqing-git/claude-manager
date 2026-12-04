// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "chrome/common/cm_browser_mode.h"

#include <algorithm>
#include <optional>
#include <utility>

#include "base/check.h"
#include "base/command_line.h"
#include "base/files/file_path.h"
#include "base/no_destructor.h"
#include "base/synchronization/lock.h"
#include "base/time/time.h"
#include "build/build_config.h"
#include "chrome/common/buildflags.h"
#include "chrome/common/cm_browser_config.h"
#include "chrome/common/cm_browser_ipc.h"

namespace cm_browser {
namespace {

constexpr char kControl[] = "cm-browser-control-handle";
constexpr char kNetwork[] = "cm-browser-network-handle";
// Mac: the first moves network data under Network/, which an older core can't
// follow; the rest stop frames, and so page screenshots, while the screen is
// locked or the window is covered or on another space.
// Windows: answers local() through a service path the account mask refuses.
#if BUILDFLAG(IS_MAC)
constexpr char kHeldFeatures[] =
    "TriggerNetworkDataMigration,CADisplayLinkInGpu,"
    "DetectSpaceChangeViaOcclusion,NotifyCompositorOfSpaceVisibilityOnMacOs,"
    "NotifyCompositorOfWindowOcclusionOnMacOs";
#elif BUILDFLAG(IS_WIN)
constexpr char kHeldFeatures[] = "FontDataServiceForCSSLocalFonts";
#endif

struct State {
  base::Lock endpoints_lock;
  std::optional<Configuration> configuration;
  mojo::PlatformHandle control;
  mojo::PlatformHandle network;
};

State& GetState() {
  static base::NoDestructor<State> state;
  return *state;
}

}  // namespace

bool Initialize() {
  auto* command = base::CommandLine::ForCurrentProcess();
  for (const char* denied : {"no-sandbox", "disable-web-security", "single-process"}) {
    if (command->HasSwitch(denied)) {
      return false;
    }
  }
  if (!command->GetSwitchValueASCII("type").empty()) {
    command->RemoveSwitch(kControl);
    command->RemoveSwitch(kNetwork);
    return true;
  }
  if (GetState().configuration || !command->GetArgs().empty() ||
      command->GetSwitchValuePath("user-data-dir").empty()) {
    return false;
  }
  for (const auto& [name, value] : command->GetSwitches()) {
#if BUILDFLAG(CM_BROWSER_GATE_BUILD)
    if (name == "remote-debugging-pipe" && value.empty()) {
      continue;
    }
#if BUILDFLAG(IS_WIN)
    if (name == "remote-debugging-io-pipes") {
      continue;
    }
#endif
#endif
    if (name != kControl && name != kNetwork && name != "user-data-dir") {
      return false;
    }
  }
  const std::string control_text = command->GetSwitchValueASCII(kControl);
  const std::string network_text = command->GetSwitchValueASCII(kNetwork);
  if (control_text == network_text) {
    return false;
  }
  auto control = AdoptConnectedEndpoint(control_text);
  auto network = AdoptConnectedEndpoint(network_text);
  if (!control || !network || !AreDifferentEndpoints(*control, *network)) {
    return false;
  }
#if BUILDFLAG(CM_BROWSER_GATE_BUILD) && BUILDFLAG(IS_WIN)
  const bool debug = command->HasSwitch("remote-debugging-pipe");
  const bool debug_handles = command->HasSwitch("remote-debugging-io-pipes");
  if (debug != debug_handles ||
      (debug_handles && !ValidatePrivateDebugPipes(
          command->GetSwitchValueASCII("remote-debugging-io-pipes"),
          *control, *network))) {
    return false;
  }
#endif
  auto frame = ReadControlFrame(*control, base::Seconds(10));
  if (!frame) {
    return false;
  }
  auto configuration = ParseConfiguration(*frame);
  // The initial message contains the private seed; keep it off argv and logs.
  std::fill(frame->begin(), frame->end(), '\0');
  if (!configuration) {
    return false;
  }
  GetState().configuration = std::move(configuration);
  GetState().control = std::move(*control);
  GetState().network = std::move(*network);
  command->RemoveSwitch(kControl);
  command->RemoveSwitch(kNetwork);
  command->AppendSwitch("no-first-run");
  command->AppendSwitch("no-default-browser-check");
#if BUILDFLAG(IS_MAC) || BUILDFLAG(IS_WIN)
  // An unbranded build applies Chromium's testing trials, so a core update
  // could otherwise switch these on for existing accounts.
  command->AppendSwitchASCII("disable-features", kHeldFeatures);
#endif
#if BUILDFLAG(CM_BROWSER_GATE_BUILD) && BUILDFLAG(IS_MAC)
  command->AppendSwitch("use-mock-keychain");
#endif
  return true;
}

bool IsManaged() {
  return GetState().configuration && GetState().configuration->url.is_valid();
}

bool CompleteInitialization() {
  if (!GetState().configuration) {
    return !base::CommandLine::ForCurrentProcess()->GetSwitchValueASCII("type").empty();
  }
  return CompleteConfiguration(*GetState().configuration);
}

const std::array<uint8_t, 32>& FingerprintSeed() {
  CHECK(IsManaged());
  return GetState().configuration->seed;
}

mojo::PlatformHandle TakeNetworkEndpoint() {
  base::AutoLock lock(GetState().endpoints_lock);
  CHECK(IsManaged());
  CHECK(GetState().network.is_valid());
  return std::move(GetState().network);
}

mojo::PlatformHandle TakeControlEndpoint() {
  base::AutoLock lock(GetState().endpoints_lock);
  CHECK(IsManaged());
  CHECK(GetState().control.is_valid());
  return std::move(GetState().control);
}

const GURL& InitialUrl() {
  CHECK(IsManaged());
  return GetState().configuration->url;
}

const std::string& AccountName() {
  CHECK(IsManaged());
  return GetState().configuration->name;
}

const std::string& Color() {
  CHECK(IsManaged());
  return GetState().configuration->color;
}

}  // namespace cm_browser
