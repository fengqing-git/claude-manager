"""Keep an elevated managed Windows browser from relaunching itself de-elevated.

With UAC on, Chromium's MaybeAutoDeElevate() (BasicStartupComplete) restarts an
elevated browser through the shell and exits. The restarted copy inherits no
control or network pipe, so a Claude Manager running as administrator could
never start an account browser. cm_browser::Initialize() runs first in
BasicStartupComplete and validates the launcher's exact switches before this
one is added, so the launcher still cannot pass it.
"""

PATH = "chrome/common/cm_browser_mode.cc"
PATHS = (PATH,)
SWITCH = "do-not-de-elevate"
ANCHOR = '  command->AppendSwitch("no-first-run");\n'


def apply(path, source):
    if path != PATH:
        raise ValueError("Unknown Windows elevation source: " + path)
    if SWITCH in source or source.count(ANCHOR) != 1:
        raise ValueError("Missing, ambiguous or repeated Windows elevation anchor")
    return source.replace(ANCHOR, ANCHOR + (
        "  // An elevated start must not relaunch through the shell: the new copy\n"
        "  // would not inherit the control and network pipes.\n"
        f'  command->AppendSwitch("{SWITCH}");\n'), 1)
