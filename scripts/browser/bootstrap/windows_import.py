"""Read no other browser profiles in managed Windows mode; keep HTML bookmarks."""

LIST = "chrome/browser/importer/importer_list.cc"
HOST = "chrome/browser/importer/external_process_importer_host.cc"
PATHS = (LIST, HOST)


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing or ambiguous Windows importer anchor")
    return source.replace(before, after, 1)


def apply(path, source):
    if path not in PATHS:
        raise ValueError("Unknown Windows importer source: " + path)
    if "cm_browser::IsManaged()" in source:
        raise ValueError("The Windows importer refusal is already present")
    anchor = '#include "build/build_config.h"'
    addition = ('#if BUILDFLAG(IS_WIN)\n'
                '#include "chrome/common/cm_browser_mode.h"\n#endif')
    if path == HOST:
        header = '#include "chrome/browser/importer/external_process_importer_host.h"'
        source = once(source, header, header + "\n\n" + anchor + "\n" + addition)
        anchor = ("    uint16_t items,\n"
                  "    ProfileWriter* writer) {\n")
        return once(source, anchor, anchor + '''#if BUILDFLAG(IS_WIN)
  if (cm_browser::IsManaged() &&
      source_profile.importer_type != user_data_importer::TYPE_BOOKMARKS_FILE) {
    Cancel();
    return;
  }
#endif
''')
    source = once(source, anchor, anchor + "\n" + addition)
    start = ("  // The first run import will automatically take settings from the first\n"
             "  // profile detected, which should be the user's current default.\n")
    source = once(source, start, '''#if BUILDFLAG(IS_WIN)
  if (!cm_browser::IsManaged()) {
#endif
''' + start)
    end = "#endif\n  if (include_interactive_profiles) {"
    return once(source, end, '''#endif
#if BUILDFLAG(IS_WIN)
  }
#endif
  if (include_interactive_profiles) {''')
