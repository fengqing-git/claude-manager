"""Disable host installation and restart integration in a managed Windows browser.

Web-app provider creation is disabled, including policy and preinstalled apps.
Browser and profile shortcuts, Jump Lists, desktop links, taskbar migration,
startup registration and restart registration never change the host. None of
these entry points controls printing, downloads or device/file dialogs.
"""

JUMPLIST = "chrome/browser/win/jumplist_factory.cc"
WEB_APPS = "chrome/browser/web_applications/web_app_utils.cc"
PROFILE_SHORTCUTS = "chrome/browser/profiles/profile_shortcut_manager_win.cc"
DESKTOP_SHORTCUTS = "chrome/browser/shortcuts/shortcut_creator_win.cc"
WINDOW_PROPERTIES = "chrome/browser/ui/views/frame/browser_window_property_manager_win.cc"
BACKGROUND = "chrome/browser/background/extensions/background_mode_manager.cc"
STARTUP = "chrome/browser/startup/startup_launch_manager.cc"
MAIN = "chrome/browser/chrome_browser_main_win.cc"
PATHS = (JUMPLIST, WEB_APPS, PROFILE_SHORTCUTS, DESKTOP_SHORTCUTS,
         WINDOW_PROPERTIES, BACKGROUND, STARTUP, MAIN)
# Strict reverse checks must reconstruct the upstream EOF whitespace as-is.
PRESERVE_TRAILING_NEWLINES = (MAIN,)


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing or ambiguous Windows integration anchor")
    return source.replace(before, after, 1)


def include(source, path):
    anchor = '#include "build/build_config.h"'
    addition = ('#if BUILDFLAG(IS_WIN)\n'
                '#include "chrome/common/cm_browser_mode.h"\n#endif')
    if anchor in source:
        return once(source, anchor, anchor + "\n" + addition)
    first_header = '#include "' + path[:-3] + '.h"'
    return once(source, first_header, first_header + "\n\n" + anchor + "\n" + addition)


def guard(source, anchor, result="return;"):
    return once(source, anchor, anchor + "#if BUILDFLAG(IS_WIN)\n"
                "  if (cm_browser::IsManaged()) {\n    " + result +
                "\n  }\n#endif\n")


def apply(path, source):
    if path not in PATHS:
        raise ValueError("Unknown Windows integration source: " + path)
    if "cm_browser::IsManaged()" in source:
        raise ValueError("The Windows integration refusal is already present")
    # shortcut_creator_win.cc implements the shared shortcut_creator.h interface.
    header_path = path.replace("shortcut_creator_win.cc", "shortcut_creator.cc")
    source = include(source, header_path)
    if path == JUMPLIST:
        return guard(source,
                     "    content::BrowserContext* context) const {\n",
                     "return nullptr;")
    if path == WEB_APPS:
        return guard(source, "bool AreWebAppsEnabled(Profile* profile) {\n",
                     "return false;")
    if path == PROFILE_SHORTCUTS:
        return guard(source, "bool ProfileShortcutManager::IsFeatureEnabled() {\n",
                     "return false;")
    if path == DESKTOP_SHORTCUTS:
        anchor = ("void CreateShortcutOnUserDesktop(ShortcutMetadata shortcut_metadata,\n"
                  "                                 ShortcutCreatorCallback complete) {\n")
        return guard(source, anchor,
                     "base::SequencedTaskRunner::GetCurrentDefault()->PostTask(\n"
                     "        FROM_HERE, base::BindOnce(std::move(complete), base::FilePath(),\n"
                     "                                  ShortcutCreatorResult::kError));\n"
                     "    return;")
    if path == WINDOW_PROPERTIES:
        return guard(source,
                     "void BrowserWindowPropertyManager::UpdateWindowProperties() {\n",
                     "ui::win::PreventWindowFromPinning(hwnd_);\n    return;")
    if path == BACKGROUND:
        return guard(source,
                     "bool BackgroundModeManager::IsBackgroundModePrefEnabled() const {\n",
                     "return false;")
    if path == STARTUP:
        return guard(source,
                     "void StartupLaunchManager::UpdateLaunchOnStartup(\n"
                     "    std::optional<StartupLaunchMode> startup_launch_mode) {\n")
    source = guard(source, "void MigratePinnedTaskBarShortcutsIfNeeded() {\n")
    source = guard(source, "void MaybeUpdateIsolationStateFromFieldTrial() {\n")
    source = guard(source,
                   "void ChromeBrowserMainPartsWin::RegisterApplicationRestart(\n"
                   "    const base::CommandLine& parsed_command_line) {\n")
    anchor = "          RemoveAppCompatEntries(current_exe);"
    return once(source, anchor, '''#if BUILDFLAG(IS_WIN)
          if (!cm_browser::IsManaged()) {
            RemoveAppCompatEntries(current_exe);
          }
#else
          RemoveAppCompatEntries(current_exe);
#endif''')
