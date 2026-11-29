"""Keep Windows' OS location permission out of managed account geolocation."""

PATH = "chrome/browser/permissions/system/system_permission_settings_win.cc"
PATHS = (PATH,)
GUARD = "    if (type == ContentSettingsType::GEOLOCATION && cm_browser::IsManaged()) {\n"


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing or ambiguous Windows geolocation anchor")
    return source.replace(before, after, 1)


def guarded(source, anchor, body):
    return once(source, anchor, anchor + "\n" + GUARD + "      " + body + "\n    }")


def apply(path, source):
    if path != PATH:
        raise ValueError("Unknown Windows geolocation source: " + path)
    if "cm_browser::" in source:
        raise ValueError("The Windows geolocation edits are already present")
    source = once(source, '#include "chrome/browser/permissions/system/system_permission_settings.h"',
                  '#include "chrome/browser/permissions/system/system_permission_settings.h"\n'
                  '#include "chrome/common/cm_browser_mode.h"')
    for method, value in (("CanPrompt", "false"), ("IsDenied", "false"), ("IsAllowed", "true")):
        source = guarded(source, f"  bool {method}(ContentSettingsType type) override {{",
                         f"return {value};")
    source = guarded(source, "  void OpenSystemSettings(content::WebContents* web_contents,\n"
                             "                          ContentSettingsType type) override {",
                     "return;")
    # Like the upstream path without a system layer, answer asynchronously.
    return guarded(source, "  void Request(ContentSettingsType type,\n"
                           "               SystemPermissionResponseCallback callback) override {",
                   "base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(\n"
                   "          FROM_HERE, std::move(callback));\n"
                   "      return;")
