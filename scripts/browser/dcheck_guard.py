"""Refuse cores compiled with fatal DCHECKs.

Non-official Chromium builds turn DCHECKs on by default, and one failing anywhere in
upstream code aborts the whole browser. Official Chrome ships without them, and so do we.
"""

ARGUMENT = "dcheck_always_on = false"
DEFINE = "-DDCHECK_ALWAYS_ON"


def require_dchecks_off(output):
    if ARGUMENT not in (output / "args.gn").read_text().splitlines():
        raise ValueError("Build the core with dcheck_always_on = false")
    ninja = output / "obj/base/base.ninja"
    if ninja.is_symlink() or not ninja.is_file():
        raise ValueError("The build output lacks its generated base rules")
    if DEFINE in ninja.read_text(errors="replace"):
        raise ValueError("The core was compiled with DCHECKs on; regenerate and rebuild it")
