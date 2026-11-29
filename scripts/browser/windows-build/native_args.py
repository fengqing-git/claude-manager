"""Select truthful manual GN toolchain paths without changing upstream files."""

import json

BASE_ARGS = '''target_os = "win"
target_cpu = "x64"
is_debug = false
is_component_build = true
is_official_build = false
dcheck_always_on = false
symbol_level = 0
blink_symbol_level = 0
v8_symbol_level = 0
use_remoteexec = false
use_reclient = false
use_siso = false
cm_browser_gate_build = true
'''
DCHECKS_OFF = "dcheck_always_on = false\n"


def legacy_manual_args(previous):
    package = previous / "portable-toolchain"
    kit = package / "Windows Kits/10"
    values = {"visual_studio_path": package.as_posix(), "visual_studio_version": "2022",
              "windows_sdk_path": kit.as_posix(), "windows_sdk_version": "10.0.28000.0",
              "wdk_path": kit.as_posix()}
    return BASE_ARGS.replace(DCHECKS_OFF, "") + "".join(name + " = " + json.dumps(value) + "\n" for name, value in values.items())


def expected_args(previous, production=False):
    if production:
        return BASE_ARGS.replace("cm_browser_gate_build = true\n", "cm_browser_gate_build = false\n")
    return BASE_ARGS


def before_dchecks_off(previous, production=False):
    """Arguments of an output configured before DCHECKs were turned off."""
    return expected_args(previous, production).replace(DCHECKS_OFF, "")


def smoke_args():
    """Upstream-only arguments: the unpatched source does not declare cm_browser_gate_build."""
    return BASE_ARGS.replace("cm_browser_gate_build = true\n", "")
