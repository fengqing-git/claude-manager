"""Keep the private diagnostic switch out of Chromium's shared buildflags."""

TARGET = 'cm_browser_diagnostic_buildflags'
HEADER = 'chrome/common/cm_browser_diagnostic_buildflags.h'
MACRO = 'CM_BROWSER_DIAGNOSTIC_BUILD'


def common(source, replace):
    marker = f'buildflag_header("{TARGET}")'
    if marker in source:
        if (source.count(marker) != 1 or
                '"CM_BROWSER_GATE_BUILD=$cm_browser_gate_build"' in source or
                source.count('"CM_BROWSER_GATE_BUILD=false"') != 1 or
                source.count(f'":{TARGET}"') != 2):
            raise ValueError('Invalid isolated diagnostic buildflags')
        return source
    source = replace(source, '    "CM_BROWSER_GATE_BUILD=$cm_browser_gate_build",',
                     '    "CM_BROWSER_GATE_BUILD=false",')
    source = replace(source, 'buildflag_header("buildflags") {', f'''buildflag_header("{TARGET}") {{
  header = "cm_browser_diagnostic_buildflags.h"
  flags = [ "{MACRO}=$cm_browser_gate_build" ]
}}

buildflag_header("buildflags") {{''')
    source = replace(source, '  deps = [\n    "//components/cdm/common:buildflags",',
                     f'  deps = [\n    ":{TARGET}",\n    "//components/cdm/common:buildflags",')
    source = replace(source, '''  deps = [
    ":buildflags",
    "//base",
    "//base/test:run_all_unittests",''', f'''  deps = [
    ":buildflags",
    ":{TARGET}",
    "//base",
    "//base/test:run_all_unittests",''')
    return source


def mode(source, replace):
    if MACRO in source:
        if ('CM_BROWSER_GATE_BUILD' in source or source.count(MACRO) != 3 or
                source.count(f'#include "{HEADER}"') != 1):
            raise ValueError('Invalid private diagnostic mode guards')
        return source
    source = replace(source, '#include "chrome/common/buildflags.h"',
                     f'#include "{HEADER}"')
    if source.count('CM_BROWSER_GATE_BUILD') != 3:
        raise ValueError('Unexpected diagnostic guard count')
    return source.replace('CM_BROWSER_GATE_BUILD', MACRO)
