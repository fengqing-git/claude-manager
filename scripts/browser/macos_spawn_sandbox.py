"""Checked edits to Chromium's earliest macOS sandbox entry."""

from macos_spawn_changes import once

POLICY = r'''// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#ifndef SANDBOX_MAC_CM_NETWORK_POLICY_H_
#define SANDBOX_MAC_CM_NETWORK_POLICY_H_
namespace sandbox {
inline constexpr char kCmProcessDeny[] =
    "\n(deny process-fork)\n(deny process-exec)\n";
inline constexpr char kCmNetworkDeny[] =
    "\n(deny network-inbound)\n(deny network-outbound)\n"
    "(deny network-bind)\n"
    "(deny network-outbound (remote tcp) (remote udp))\n"
    "(deny network-bind network-inbound (local tcp) (local udp))\n"
    "(deny network-outbound (literal \"/private/var/run/mDNSResponder\") "
    "(literal \"/var/run/mDNSResponder\") "
    "(control-name \"com.apple.netsrc\"))\n"
    "(deny mach-lookup "
    "(global-name \"com.apple.dnssd.service\") "
    "(global-name \"com.apple.mDNSResponder.control\") "
    "(global-name \"com.apple.mDNSResponder.log_utility\") "
    "(global-name \"com.apple.nsurlsessiond\") "
    "(global-name \"com.apple.nsurlsessiond-launchondemand\"))\n";
inline constexpr char kCmNetworkOnly[] =
    "(version 1)\n(allow default)\n"
    "(deny process-fork)\n(deny process-exec)\n"
    "(deny network-inbound)\n(deny network-outbound)\n"
    "(deny network-bind)\n"
    "(deny network-outbound (remote tcp) (remote udp))\n"
    "(deny network-bind network-inbound (local tcp) (local udp))\n"
    "(deny network-outbound (literal \"/private/var/run/mDNSResponder\") "
    "(literal \"/var/run/mDNSResponder\") "
    "(control-name \"com.apple.netsrc\"))\n"
    "(deny mach-lookup "
    "(global-name \"com.apple.dnssd.service\") "
    "(global-name \"com.apple.mDNSResponder.control\") "
    "(global-name \"com.apple.mDNSResponder.log_utility\") "
    "(global-name \"com.apple.nsurlsessiond\") "
    "(global-name \"com.apple.nsurlsessiond-launchondemand\"))\n";
}  // namespace sandbox
#endif
'''

EARLY_ROLE = r'''bool IsCmUnsandboxedUtility(int argc, const char* const* argv) {
  bool utility = false;
  bool no_native_policy = false;
  for (int i = 1; i < argc; ++i) {
    const auto argument = UNSAFE_TODO(std::string_view(argv[i]));
    if (argument.starts_with("--type")) {
      if (utility || argument != "--type=utility") {
        return false;
      }
      utility = true;
    }
    if (argument.starts_with("--service-sandbox-type")) {
      if (no_native_policy || argument != "--service-sandbox-type=none") {
        return false;
      }
      no_native_policy = true;
    }
    if (argument.starts_with("--no-sandbox")) {
      return false;
    }
  }
  return utility && no_native_policy;
}

'''

def apply(path: str, source: str) -> str:
    if path == "sandbox/mac/BUILD.gn":
        return once(source, '    "sandbox_serializer.cc",',
                      '    "cm_network_policy.h",\n    "sandbox_serializer.cc",')
    if path == "sandbox/policy/mac/sandbox_mac.mm":
        source = once(source, '#include "base/logging.h"', '''#include "base/logging.h"
#include "base/process/cm_spawn_broker_mac.h"
#include "sandbox/mac/cm_network_policy.h"''')
        return once(source, '  return kSeatbeltPolicyString_common + profile_suffix;', '''  std::string profile = kSeatbeltPolicyString_common + profile_suffix;
  if (base::IsCmSpawnBrokerEnabled()) {
    profile += sandbox::kCmNetworkDeny;
    profile += sandbox::kCmProcessDeny;
  }
  return profile;''')
    if path == "content/browser/child_process_launcher_helper_mac.cc":
        source = once(source, '#include "sandbox/mac/seatbelt_exec.h"',
                      '#include "sandbox/mac/seatbelt_exec.h"\n#include "base/process/cm_spawn_broker_mac.h"')
        source = once(source, '    const std::string* cached_policy =\n        SandboxProfileCache::Get().Query(sandbox_type);', '''    const std::string* cached_policy = base::IsCmSpawnBrokerEnabled() ? nullptr :
        SandboxProfileCache::Get().Query(sandbox_type);''')
        return once(source, '          sandbox::policy::CanCacheSandboxPolicy(sandbox_type);', '''          !base::IsCmSpawnBrokerEnabled() &&
          sandbox::policy::CanCacheSandboxPolicy(sandbox_type);''')
    if path == "sandbox/mac/sandbox_serializer.cc":
        source = once(source, '#include <optional>', '#include <cstdlib>\n#include <optional>')
        source = once(source, '#include "sandbox/mac/sandbox_logging.h"',
                      '#include "sandbox/mac/sandbox_logging.h"\n#include "sandbox/mac/cm_network_policy.h"')
        return once(source, '  switch (deserialized_policy->mode) {', '''  if (std::getenv("CM_CHROMIUM_PARENT_PID")) {
    if (deserialized_policy->mode != Target::kSource) {
      logging::Error("Managed helper requires a source sandbox policy");
      return false;
    }
    deserialized_policy->profile += kCmNetworkDeny;
    deserialized_policy->profile += kCmProcessDeny;
  }
  switch (deserialized_policy->mode) {''')
    if path == "sandbox/mac/seatbelt_exec.cc":
        return once(source, '  str->resize(buf_len);', '''  if (buf_len == 0 || buf_len > 1024 * 1024) {
    logging::Error("SeatbeltExec: invalid policy length");
    return false;
  }
  str->resize(buf_len);''')
    if path == "chrome/app/chrome_exe_main_mac.cc":
        source = once(source, '#include <memory>', '#include <memory>\n#include <string_view>')
        fatal = ('[[clang::not_tail_called]] [[noreturn]] void FatalError(const char* format,\n'
                 '                                                        ...) {')
        source = once(source, fatal, '#if defined(HELPER_EXECUTABLE)\n' + EARLY_ROLE +
                      '#endif\n\n' + fatal)
        source = once(source, '#include "sandbox/mac/seatbelt_exec.h"  // nogncheck', '''#include "sandbox/mac/seatbelt_exec.h"  // nogncheck
#include "sandbox/mac/seatbelt.h"  // nogncheck
#include "sandbox/mac/cm_network_policy.h"  // nogncheck''')
        return once(source, '''    if (!seatbelt.server->InitializeSandbox()) {
      FatalError("Failed to initialize sandbox.");
    }
  }
#endif''', '''    if (!seatbelt.server->InitializeSandbox()) {
      FatalError("Failed to initialize sandbox.");
    }
  } else if (getenv("CM_CHROMIUM_PARENT_PID")) {
    if (!IsCmUnsandboxedUtility(argc, argv)) {
      FatalError("Managed helper requires its native sandbox policy.");
    }
    std::string error;
    if (!sandbox::Seatbelt::Init(sandbox::kCmNetworkOnly, 0, &error)) {
      FatalError("Failed to initialize managed helper network sandbox.");
    }
  }
#endif''')
    if path == "chrome/app/chrome_main_delegate.cc":
        source = once(source, '#include "chrome/common/cm_browser_mode.h"', '''#include "chrome/common/cm_browser_mode.h"
#if BUILDFLAG(IS_MAC)
#include "base/process/cm_spawn_broker_mac.h"
#endif''')
        return once(source, '''  crash_reporter::InitializeCrashpad(initial_client, process_type);''', '''  if (!base::IsCmControlledProcess()) {
    crash_reporter::InitializeCrashpad(initial_client, process_type);
  }''')
    if path == "chrome/browser/notifications/mac/notification_platform_bridge_mac.cc":
        source = once(source, '#include <utility>', '#include <set>\n#include <utility>')
        source = once(source, '#include "base/feature_list.h"',
                      '#include "base/feature_list.h"\n#include "base/process/cm_spawn_broker_mac.h"')
        source = once(source, 'NotificationPlatformBridgeMac::NotificationPlatformBridgeMac(', '''namespace {
class CmLocalNotificationBridge final : public NotificationPlatformBridge {
 public:
  void Display(NotificationHandler::Type, Profile*,
      const message_center::Notification&,
      std::unique_ptr<NotificationCommon::Metadata>) override {}
  void Close(Profile*, const std::string&) override {}
  void GetDisplayed(Profile*, GetDisplayedNotificationsCallback callback) const override {
    std::move(callback).Run(std::set<std::string>(), false);
  }
  void GetDisplayedForOrigin(Profile*, const GURL&,
      GetDisplayedNotificationsCallback callback) const override {
    std::move(callback).Run(std::set<std::string>(), false);
  }
  void SetReadyCallback(NotificationBridgeReadyCallback callback) override {
    std::move(callback).Run(true);
  }
  void DisplayServiceShutDown(Profile*) override {}
};
}  // namespace

NotificationPlatformBridgeMac::NotificationPlatformBridgeMac(''')
        return once(source, '''NotificationPlatformBridge::Create() {
''', '''NotificationPlatformBridge::Create() {
  if (base::IsCmControlledProcess()) {
    return std::make_unique<CmLocalNotificationBridge>();
  }
''')
    if path == "chrome/browser/mac/install_from_dmg.mm":
        source = once(source, '#include "chrome/browser/mac/install_from_dmg.h"',
                      '#include "chrome/browser/mac/install_from_dmg.h"\n#include "base/process/cm_spawn_broker_mac.h"')
        return once(source, 'bool MaybeInstallFromDiskImage() {', '''bool MaybeInstallFromDiskImage() {
  if (base::IsCmControlledProcess()) {
    return false;
  }''')
    if path == "chrome/browser/updater/browser_updater_helper_client_mac.mm":
        source = once(source, '#include "base/logging.h"',
                      '#include "base/logging.h"\n#include "base/process/cm_spawn_broker_mac.h"')
        source = once(source, 'BrowserUpdaterHelperClientMac::BrowserUpdaterHelperClientMac() {', '''BrowserUpdaterHelperClientMac::BrowserUpdaterHelperClientMac() {
  if (base::IsCmControlledProcess()) {
    return;
  }''')
        return once(source, '''  DCHECK_CALLED_ON_VALID_SEQUENCE(sequence_checker_);
  __block base::OnceCallback<void(int)> block_callback =''', '''  DCHECK_CALLED_ON_VALID_SEQUENCE(sequence_checker_);
  if (base::IsCmControlledProcess()) {
    base::SequencedTaskRunner::GetCurrentDefault()->PostTask(FROM_HERE,
        base::BindOnce(std::move(callback), kPrivilegedHelperConnectionFailed));
    return;
  }
  __block base::OnceCallback<void(int)> block_callback =''')
    if path == "chrome/browser/platform_util_mac.mm":
        source = once(source, '#include "base/logging.h"',
                      '#include "base/logging.h"\n#include "base/process/cm_spawn_broker_mac.h"')
        source = once(source, 'void OpenFileOnMainThread(const base::FilePath& full_path) {', '''void OpenFileOnMainThread(const base::FilePath& full_path) {
  if (base::IsCmControlledProcess()) {
    return;
  }''')
        source = once(source, 'void PlatformOpenVerifiedItem(const base::FilePath& path, OpenItemType type) {', '''void PlatformOpenVerifiedItem(const base::FilePath& path, OpenItemType type) {
  if (base::IsCmControlledProcess() && type == OPEN_FILE) {
    return;
  }''')
        return once(source, 'void OpenExternal(const GURL& url) {', '''void OpenExternal(const GURL& url) {
  if (base::IsCmControlledProcess()) {
    return;
  }''')
    if path == "chrome/browser/platform_util.cc":
        source = once(source, '#include "build/build_config.h"', '''#include "build/build_config.h"
#if BUILDFLAG(IS_MAC)
#include "base/process/cm_spawn_broker_mac.h"
#endif''')
        return once(source, '  CHECK_CURRENTLY_ON(BrowserThread::UI, base::NotFatalUntil::M162);', '''  CHECK_CURRENTLY_ON(BrowserThread::UI, base::NotFatalUntil::M162);
#if BUILDFLAG(IS_MAC)
  if (base::IsCmControlledProcess() && item_type == OPEN_FILE) {
    if (callback) {
      content::GetUIThreadTaskRunner({})->PostTask(FROM_HERE,
          base::BindOnce(std::move(callback), OPEN_FAILED_FILE_ERROR));
    }
    return;
  }
#endif''')
    if path == "chrome/browser/mac/code_sign_clone_manager.mm":
        source = once(source, '#include "base/logging.h"',
                      '#include "base/logging.h"\n#include "base/process/cm_spawn_broker_mac.h"')
        source = once(source, '''  if (!base::FeatureList::IsEnabled(kMacAppCodeSignClone) || src_path.empty() ||''', '''  if (base::IsCmControlledProcess()) {
    return;
  }
  if (!base::FeatureList::IsEnabled(kMacAppCodeSignClone) || src_path.empty() ||''')
        return once(source, '''int ChromeCodeSignCloneCleanupMain(
    content::MainFunctionParams main_parameters) {''', '''int ChromeCodeSignCloneCleanupMain(
    content::MainFunctionParams main_parameters) {
  if (base::IsCmControlledProcess()) {
    return 1;
  }''')
    if path == "content/browser/child_process_host_impl.cc":
        source = once(source, '#include "base/apple/foundation_util.h"',
                      '#include "base/apple/foundation_util.h"\n#include "base/process/cm_spawn_broker_mac.h"')
        return once(source, '    if (base::FeatureList::IsEnabled(features::kAperitifHelpers)) {',
                    '    if (!base::IsCmControlledProcess() &&\n        base::FeatureList::IsEnabled(features::kAperitifHelpers)) {')
    if path == "chrome/browser/process_singleton_posix.cc":
        source = once(source, '#include "build/build_config.h"', '''#include "build/build_config.h"
#if BUILDFLAG(IS_MAC)
#include "base/process/cm_spawn_broker_mac.h"
#endif''')
        source = once(source, '''  if (!socket_dir_.CreateUniqueTempDir(/*prefix=*/FILE_PATH_LITERAL(""))) {''', '''  bool created_socket_directory = false;
#if BUILDFLAG(IS_MAC)
  if (base::IsCmControlledProcess()) {
    auto directory = base::CmSingletonDirectory();
    if (!directory) {
      LOG(ERROR) << "Invalid managed singleton directory";
      return false;
    }
    created_socket_directory = socket_dir_.Set(*directory);
  } else
#endif
  {
    created_socket_directory =
        socket_dir_.CreateUniqueTempDir(/*prefix=*/FILE_PATH_LITERAL(""));
  }
  if (!created_socket_directory) {''')
        source = once(source, 'bool ProcessSingleton::KillProcessByLockPath(bool is_connected_to_socket) {', '''bool ProcessSingleton::KillProcessByLockPath(bool is_connected_to_socket) {
#if BUILDFLAG(IS_MAC)
  if (base::IsCmControlledProcess()) {
    return false;
  }
#endif''')
        return once(source, 'void ProcessSingleton::KillProcess(int pid) {', '''void ProcessSingleton::KillProcess(int pid) {
#if BUILDFLAG(IS_MAC)
  if (base::IsCmControlledProcess()) {
    return;
  }
#endif''')
    if path == "services/network/p2p/socket_udp.cc":
        source = once(source, '#include "build/build_config.h"', '''#include "build/build_config.h"
#if BUILDFLAG(IS_MAC)
#include "base/process/cm_spawn_broker_mac.h"
#endif''')
        return once(source, '''  DCHECK(!socket_);
  DCHECK((min_port == 0 && max_port == 0) || min_port > 0);''', '''#if BUILDFLAG(IS_MAC)
  if (base::IsCmControlledProcess()) {
    OnError();
    return;
  }
#endif
  DCHECK(!socket_);
  DCHECK((min_port == 0 && max_port == 0) || min_port > 0);''')
    raise ValueError(f"no edit for {path}")


PATHS = (
    "sandbox/mac/BUILD.gn",
    "sandbox/policy/mac/sandbox_mac.mm",
    "content/browser/child_process_launcher_helper_mac.cc",
    "sandbox/mac/sandbox_serializer.cc",
    "sandbox/mac/seatbelt_exec.cc",
    "chrome/app/chrome_exe_main_mac.cc",
    "chrome/app/chrome_main_delegate.cc",
    "chrome/browser/notifications/mac/notification_platform_bridge_mac.cc",
    "chrome/browser/mac/install_from_dmg.mm",
    "chrome/browser/updater/browser_updater_helper_client_mac.mm",
    "chrome/browser/platform_util_mac.mm",
    "chrome/browser/platform_util.cc",
    "chrome/browser/mac/code_sign_clone_manager.mm",
    "content/browser/child_process_host_impl.cc",
    "chrome/browser/process_singleton_posix.cc",
    "services/network/p2p/socket_udp.cc",
)
