"""Offline source contracts; Windows execution remains a separate gate."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from bootstrap import windows_import, windows_integration, windows_notifications


def translation_unit(path, body, header=None):
    return '#include "' + (header or path[:-3] + '.h') + '"\n' + body


FIXTURES = {
    windows_integration.JUMPLIST: '''std::unique_ptr<KeyedService>
JumpListFactory::BuildServiceInstanceForBrowserContext(
    content::BrowserContext* context) const {
  return base::WrapUnique(new JumpList(Profile::FromBrowserContext(context)));
}
''',
    windows_integration.WEB_APPS: '''bool AreWebAppsEnabled(Profile* profile) {
  if (!profile || profile->IsSystemProfile()) {
    return false;
  }
  return !profile->IsOffTheRecord();
}
''',
    windows_integration.PROFILE_SHORTCUTS: '''bool ProfileShortcutManager::IsFeatureEnabled() {
  base::CommandLine* command_line = base::CommandLine::ForCurrentProcess();
  if (command_line->HasSwitch(switches::kEnableProfileShortcutManager))
    return true;
  policy::path_parser::CheckUserDataDirPolicy(&policy_user_data_dir);
}
''',
    windows_integration.DESKTOP_SHORTCUTS: '''void CreateShortcutOnUserDesktop(ShortcutMetadata shortcut_metadata,
                                 ShortcutCreatorCallback complete) {
  CHECK(shortcut_metadata.IsValid());
  const GURL& shortcut_url = shortcut_metadata.shortcut_url;
  base::FilePath chrome_proxy_path = GetChromeProxyPath();
}
''',
    windows_integration.WINDOW_PROPERTIES: '''void BrowserWindowPropertyManager::UpdateWindowProperties() {
  const BrowserWindowInterface* browser = view_->browser();
  ui::win::SetAppDetailsForWindow(app_id, icon_path, 0, command_line_string,
                                  pinned_name, hwnd_);
}
''',
    windows_integration.BACKGROUND: '''bool BackgroundModeManager::IsBackgroundModePrefEnabled() const {
  PrefService* service = g_browser_process->local_state();
  DCHECK(service);
  return service->GetBoolean(prefs::kBackgroundModeEnabled);
}
''',
    windows_integration.STARTUP: '''void StartupLaunchManager::UpdateLaunchOnStartup(
    std::optional<StartupLaunchMode> startup_launch_mode) {
  task_runner_->PostTask(
      FROM_HERE, startup_launch_mode.has_value()
                     ? base::BindOnce(auto_launch_util::EnableStartAtLogin,
                                      *startup_launch_mode)
                     : base::BindOnce(auto_launch_util::DisableStartAtLogin));
}
''',
    windows_integration.MAIN: '''void MigratePinnedTaskBarShortcutsIfNeeded() {
  shell_integration::win::MigrateTaskbarPins(callback);
}
void MaybeUpdateIsolationStateFromFieldTrial() {
  chrome::SetIsolationState(state, local_state, callback);
}
void ChromeBrowserMainPartsWin::RegisterApplicationRestart(
    const base::CommandLine& parsed_command_line) {
  base::ScopedNativeLibrary library(base::FilePath(L"kernel32.dll"));
}
void PostBrowserStart() {
          RemoveAppCompatEntries(current_exe);
}
''',
}

NOTIFICATIONS = '''#include "chrome/common/chrome_switches.h"
// static
std::unique_ptr<NotificationPlatformBridge>
NotificationPlatformBridge::Create() {
  return std::make_unique<NotificationPlatformBridgeWin>();
}
bool NotificationPlatformBridge::CanHandleType(
    NotificationHandler::Type notification_type) {
  return notification_type != NotificationHandler::Type::TRANSIENT;
}
bool NotificationPlatformBridgeWin::SystemNotificationEnabled() {
  return base::FeatureList::IsEnabled(features::kNativeNotifications);
}
'''

IMPORT_LIST = '''#include "build/build_config.h"
std::vector<user_data_importer::SourceProfile> DetectSourceProfilesWorker() {
  std::vector<user_data_importer::SourceProfile> profiles;
  // The first run import will automatically take settings from the first
  // profile detected, which should be the user's current default.
#if BUILDFLAG(IS_WIN)
  DetectBuiltinWindowsProfiles(&profiles);
  DetectFirefoxProfiles(locale, &profiles);
#elif BUILDFLAG(IS_MAC)
  DetectSafariProfiles(&profiles);
#else
  DetectFirefoxProfiles(locale, &profiles);
#endif
  if (include_interactive_profiles) {
    profiles.push_back(bookmarks_profile);
  }
  return profiles;
}
'''

IMPORT_HOST = translation_unit(windows_import.HOST, '''void ExternalProcessImporterHost::StartImportSettings(
    const user_data_importer::SourceProfile& source_profile,
    Profile* target_profile,
    uint16_t items,
    ProfileWriter* writer) {
  DCHECK(!profile_);
  if (!CheckForFirefoxLock(source_profile)) {
    Cancel();
    return;
  }
  LaunchImportIfReady();
}
''')


def fixture(path):
    header = path.replace("shortcut_creator_win.cc", "shortcut_creator.cc")[:-3] + ".h"
    return translation_unit(path, FIXTURES[path], header)


class IntegrationTests(unittest.TestCase):
    def test_every_host_entry_rejects_managed_windows_before_its_body(self):
        for path in windows_integration.PATHS:
            with self.subTest(path=path):
                result = windows_integration.apply(path, fixture(path))
                self.assertIn('#if BUILDFLAG(IS_WIN)\n#include "chrome/common/cm_browser_mode.h"', result)
                first_body = FIXTURES[path].index("{\n")
                self.assertIn(FIXTURES[path][:first_body + 2] +
                              "#if BUILDFLAG(IS_WIN)\n  if (cm_browser::IsManaged())", result)

    def test_desktop_failure_completes_asynchronously_before_any_icon_or_file(self):
        path = windows_integration.DESKTOP_SHORTCUTS
        result = windows_integration.apply(path, fixture(path))
        guard = result[result.index("  if (cm_browser::IsManaged())"):result.index("  CHECK(")]
        self.assertIn("PostTask(", guard)
        self.assertEqual(guard.count("std::move(complete)"), 1)
        self.assertIn("ShortcutCreatorResult::kError", guard)
        self.assertIn("return;", guard)

    def test_startup_refuses_both_add_and_remove_operations(self):
        path = windows_integration.STARTUP
        result = windows_integration.apply(path, fixture(path))
        self.assertLess(result.index("if (cm_browser::IsManaged())"),
                        result.index("task_runner_->PostTask("))
        self.assertIn("auto_launch_util::EnableStartAtLogin", result)
        self.assertIn("auto_launch_util::DisableStartAtLogin", result)

    def test_pinning_is_refused_without_a_relaunch_command(self):
        path = windows_integration.WINDOW_PROPERTIES
        result = windows_integration.apply(path, fixture(path))
        self.assertIn("PreventWindowFromPinning(hwnd_);\n    return;", result)
        self.assertLess(result.index("PreventWindowFromPinning"), result.index("SetAppDetailsForWindow"))

    def test_every_recipe_refuses_repeated_or_ambiguous_upstream_inputs(self):
        inputs = [(windows_integration, path, fixture(path)) for path in FIXTURES]
        inputs.extend(((windows_notifications, windows_notifications.PATH, NOTIFICATIONS),
                       (windows_import, windows_import.LIST, IMPORT_LIST),
                       (windows_import, windows_import.HOST, IMPORT_HOST)))
        for recipe, path, source in inputs:
            with self.subTest(path=path):
                with self.assertRaises(ValueError):
                    recipe.apply(path, recipe.apply(path, source))
                with self.assertRaises(ValueError):
                    recipe.apply(path, source + source)
                with self.assertRaises(ValueError):
                    recipe.apply(path, "upstream changed\n")


class NotificationTests(unittest.TestCase):
    def test_no_native_bridge_is_created_or_used_as_a_fallback(self):
        result = windows_notifications.apply(windows_notifications.PATH, NOTIFICATIONS)
        self.assertLess(result.index("return std::make_unique<CmLocalNotificationBridge>()"),
                        result.index("return std::make_unique<NotificationPlatformBridgeWin>()"))
        ready = result[result.index("void SetReadyCallback("):]
        self.assertIn("std::move(callback).Run(true);", ready)
        for function in ("CanHandleType(", "SystemNotificationEnabled() {"):
            body = result[result.index(function):]
            self.assertLess(body.index("if (cm_browser::IsManaged())"), body.index("return true;"))
        self.assertEqual(result.count("Run(std::set<std::string>(), false)"), 2)


class ImportTests(unittest.TestCase):
    def test_host_discovery_is_skipped_but_interactive_html_bookmarks_remain(self):
        result = windows_import.apply(windows_import.LIST, IMPORT_LIST)
        self.assertLess(result.index("if (!cm_browser::IsManaged())"),
                        result.index("DetectBuiltinWindowsProfiles"))
        self.assertIn("#endif\n#if BUILDFLAG(IS_WIN)\n  }\n#endif\n"
                      "  if (include_interactive_profiles)", result)
        self.assertIn("DetectSafariProfiles(&profiles);", result)

    def test_a_direct_host_import_is_cancelled_before_a_profile_is_read(self):
        result = windows_import.apply(windows_import.HOST, IMPORT_HOST)
        self.assertLess(result.index("source_profile.importer_type !="),
                        result.index("CheckForFirefoxLock(source_profile)"))
        self.assertIn("user_data_importer::TYPE_BOOKMARKS_FILE", result)
        self.assertIn("Cancel();\n    return;\n  }\n#endif", result)


if __name__ == "__main__":
    unittest.main()
