"""Keep the host's regional settings out of a managed Windows browser.

On Windows the account `--lang` already reaches the application locale through
Chrome's command-line pref store; only the fallback differs. The resolver is
shared, but macOS has no further candidates and uses en-US, while Windows would
try the host's UI languages next. Form controls would also use the host's own
region whenever it shares the account's language, directly or through the
browser-side locale proxy, and HTML-in-canvas lets a page read that text.
"""

PATH = "ui/base/l10n/l10n_util.cc"
FORMS = "third_party/blink/renderer/platform/text/locale_win.cc"
PROXY = "content/browser/sandbox_support_win_impl.cc"
PATHS = (PATH, FORMS, PROXY)
ANCHOR = "  for (const LanguageTag& candidate : GetCandidates()) {"
RENDERER = 'base::CommandLine::ForCurrentProcess()->HasSwitch("cm-browser-timezone")'
BROWSER = 'base::CommandLine::ForCurrentProcess()->HasSwitch("cm-browser-account-geolocation")'


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing or ambiguous Windows locale anchor")
    return source.replace(before, after, 1)


def apply(path, source):
    if path not in PATHS:
        raise ValueError("Unknown Windows locale source: " + path)
    if "managed account browser" in source or "cm-browser-" in source:
        raise ValueError("The Windows locale edit is already present")
    if path == FORMS:
        source = once(source, '#include "base/check_op.h"',
                      '#include "base/check_op.h"\n#include "base/command_line.h"')
        source = once(source, "  if (DeprecatedEqualIgnoringCase(locale_language_code,",
                      "  if (!" + RENDERER + " &&\n"
                      "      DeprecatedEqualIgnoringCase(locale_language_code,")
        return once(source, "  bool defaults_for_locale = WebTestSupport::IsRunningWebTest();",
                    "  bool defaults_for_locale = WebTestSupport::IsRunningWebTest() ||\n"
                    "      " + RENDERER + ";")
    if path == PROXY:
        source = once(source, '#include "base/containers/span.h"',
                      '#include "base/command_line.h"\n#include "base/containers/span.h"')
        return once(source, "  if (base::EqualsCaseInsensitiveASCII(locale_language_code,",
                    "  if (!" + BROWSER + " &&\n"
                    "      base::EqualsCaseInsensitiveASCII(locale_language_code,")
    function = source.index("std::string GetApplicationLocaleInternal(")
    if source.index(ANCHOR) < function:
        raise ValueError("The Windows locale anchor moved out of the application locale resolver")
    return once(source, ANCHOR, '''#if BUILDFLAG(IS_WIN)
  // A managed account browser always passes its language; never fall back to
  // the host's UI languages when it lacks localization data.
  if (base::CommandLine::InitializedForCurrentProcess() &&
      !base::CommandLine::ForCurrentProcess()->GetSwitchValueASCII("lang").empty()) {
    return IsResourceBundleLocale(GetKnownLanguageTag("en-US")) ? "en-US" : "";
  }
#endif
''' + ANCHOR)
