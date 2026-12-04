"""Keep a managed Windows browser from handing URLs or files to other programs.

A launched handler, Explorer window or shell extension runs outside the
browser's WFP AppID rules, so it could reach the network directly. macOS refuses
the same launches in its controlled-spawn layer; Windows refuses folders too,
because Explorer renders downloaded shortcuts and icons it may fetch remotely.
In-browser navigation is unaffected.
"""

WIN = "chrome/browser/platform_util_win.cc"
COMMON = "chrome/browser/platform_util.cc"
PATHS = (WIN, COMMON)
GUARD = "\n  if (cm_browser::IsManaged()) {\n    return;\n  }"


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing or ambiguous Windows shell anchor")
    return source.replace(before, after, 1)


def apply(path, source):
    if "cm_browser::IsManaged()" in source:
        raise ValueError("The Windows shell refusal is already present")
    if path == WIN:
        source = once(source, '#include "chrome/browser/platform_util_internal.h"',
                      '#include "chrome/browser/platform_util_internal.h"\n'
                      '#include "chrome/common/cm_browser_mode.h"')
        for anchor in ("void ShowItemInFolder(Profile* profile, const base::FilePath& full_path) {",
                       "void PlatformOpenVerifiedItem(const base::FilePath& path, OpenItemType type) {",
                       "void OpenFileWithDialog(const base::FilePath& full_path) {\n"
                       "  CHECK_CURRENTLY_ON(BrowserThread::UI);",
                       "void OpenExternal(const GURL& url) {\n"
                       "  CHECK_CURRENTLY_ON(BrowserThread::UI, base::NotFatalUntil::M162);"):
            source = once(source, anchor, anchor + GUARD)
        return source
    if path == COMMON:
        source = once(source, '#include "build/build_config.h"', '''#include "build/build_config.h"
#if BUILDFLAG(IS_WIN)
#include "chrome/common/cm_browser_mode.h"
#endif''')
        return once(source, "  CHECK_CURRENTLY_ON(BrowserThread::UI, base::NotFatalUntil::M162);", '''  CHECK_CURRENTLY_ON(BrowserThread::UI, base::NotFatalUntil::M162);
#if BUILDFLAG(IS_WIN)
  if (cm_browser::IsManaged()) {
    if (callback) {
      content::GetUIThreadTaskRunner({})->PostTask(
          FROM_HERE, base::BindOnce(std::move(callback), OPEN_FAILED_FILE_ERROR));
    }
    return;
  }
#endif''')
    raise ValueError("Unknown Windows shell source: " + path)
