"""Give Windows the macOS account-locale fallback instead of the host language.

On Windows the account `--lang` already reaches the application locale through
Chrome's command-line pref store; only the fallback differs. macOS resolves the
account language or uses en-US, while upstream Windows would try the host's UI
language next.
"""

PATH = "ui/base/l10n/l10n_util.cc"
PATHS = (PATH,)
ANCHOR = "  for (const LanguageTag& candidate : GetCandidates()) {"


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing or ambiguous Windows locale anchor")
    return source.replace(before, after, 1)


def apply(path, source):
    if path != PATH:
        raise ValueError("Unknown Windows locale source: " + path)
    if "managed account browser" in source:
        raise ValueError("The Windows locale edit is already present")
    function = source.index("std::string GetApplicationLocaleInternalNonMac(")
    if source.index(ANCHOR) < function:
        raise ValueError("The Windows locale anchor moved out of the non-Mac resolver")
    return once(source, ANCHOR, '''#if BUILDFLAG(IS_WIN)
  // A managed account browser always passes its language; never fall back to
  // the host's UI languages when it lacks localization data.
  if (base::CommandLine::InitializedForCurrentProcess() &&
      !base::CommandLine::ForCurrentProcess()->GetSwitchValueASCII("lang").empty()) {
    return IsResourceBundleLocale(GetKnownLanguageTag("en-US")) ? "en-US" : "";
  }
#endif
''' + ANCHOR)
