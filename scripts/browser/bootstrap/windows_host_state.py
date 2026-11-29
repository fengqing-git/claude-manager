"""Keep the Windows host's installed software out of a managed browser.

Extensions from the host's registry, policy or preinstall locations are ignored;
component extensions stay. Pages cannot query installed Windows apps. Host proxy
settings are ignored on both platforms by managed_proxy.py.
"""

EXTENSIONS = "chrome/browser/extensions/external_provider_impl.cc"
INSTALLED_APPS = "content/browser/installedapp/installed_app_provider_impl.cc"
PATHS = (EXTENSIONS, INSTALLED_APPS)
# Appended to the browser process command line by cm_browser_mode.cc; content/
# cannot depend on chrome/common.
MANAGED_SWITCH = "cm-browser-account-geolocation"


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing or ambiguous Windows host state anchor")
    return source.replace(before, after, 1)


def apply(path, source):
    if path == EXTENSIONS:
        if "cm_browser::" in source:
            raise ValueError("The Windows extension edit is already present")
        source = once(source, '#include "chrome/common/chrome_switches.h"',
                      '#include "chrome/common/chrome_switches.h"\n'
                      '#include "chrome/common/cm_browser_mode.h"')
        anchor = ('  TRACE_EVENT0("browser,startup",\n'
                  '               "ExternalProviderImpl::CreateExternalProviders");\n')
        return once(source, anchor, anchor + '''#if BUILDFLAG(IS_WIN)
  // A managed browser takes nothing from the host's registry, policy or
  // preinstall locations; only component extensions remain.
  if (cm_browser::IsManaged()) {
    provider_list->push_back(std::make_unique<ExternalProviderImpl>(
        service, base::MakeRefCounted<ExternalComponentLoader>(profile), profile,
        ManifestLocation::kInvalidLocation, ManifestLocation::kExternalComponent,
        Extension::FROM_WEBSTORE | Extension::WAS_INSTALLED_BY_DEFAULT));
    return;
  }
#endif
''')
    if path == INSTALLED_APPS:
        if MANAGED_SWITCH in source:
            raise ValueError("The Windows installed apps edit is already present")
        source = once(source, '#include "build/build_config.h"',
                      '#include "base/command_line.h"\n#include "build/build_config.h"')
        return once(source,
                    "  if (base::FeatureList::IsEnabled(features::kFilterInstalledAppsWinMatching)) {",
                    "  if (!base::CommandLine::ForCurrentProcess()->HasSwitch(\n"
                    f'          "{MANAGED_SWITCH}") &&\n'
                    "      base::FeatureList::IsEnabled(features::kFilterInstalledAppsWinMatching)) {")
    raise ValueError("Unknown Windows host state source: " + path)
