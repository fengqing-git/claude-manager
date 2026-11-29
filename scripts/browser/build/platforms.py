"""Per-platform checkout layout, pinned build tools and GN arguments."""

import platform as host
import sys
from dataclasses import dataclass
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from prepare_support import checkout_paths

REPOSITORY = HERE.parents[2]
MACOS = "macos-arm64"
WINDOWS = "windows-x64"
PLATFORMS = (MACOS, WINDOWS)
TARGETS = {MACOS: ("mac", "arm64"), WINDOWS: ("win", "x64")}
ARGS = '''target_os = "{os}"
target_cpu = "{cpu}"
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
TESTS = ("cm_browser_bootstrap_unittests", "cm_account_fingerprint_unittests",
         "cm_browser_network_unittests", "cm_browser_geolocation_unittests",
         "cm_account_rendering_unittests", "cm_account_media_unittests",
         "cm_local_body_unittests")
# Non-official builds default to fatal DCHECKs; official Chrome ships without them.
DCHECKS_OFF = "dcheck_always_on = false\n"
MACOS_TESTS = ("cm_spawn_broker_unittests", "cm_profile_crypto_unittests")
WINDOWS_TESTS = ("cm_profile_crypto_unittests",)


@dataclass(frozen=True)
class Layout:
    platform: str
    root: Path
    work: Path

    @property
    def windows(self):
        return self.platform == WINDOWS

    @property
    def source(self):
        return self.work / "src"

    @property
    def state(self):
        return self.work / "native-build"

    @property
    def output(self):
        return self.source / "out/CmGate"

    @property
    def gn(self):
        return self.source / ("buildtools/win/gn.exe" if self.windows else "buildtools/mac/gn")

    @property
    def ninja(self):
        return self.source / ("third_party/ninja/ninja" + (".exe" if self.windows else ""))

    @property
    def python_directory(self):
        return self.source / "third_party/cpython3/host/bin"

    @property
    def python(self):
        return self.python_directory / ("python3.exe" if self.windows else "python3")

    @property
    def tests(self):
        return frozenset(TESTS + (WINDOWS_TESTS if self.windows else MACOS_TESTS))

    def executable(self, target):
        return self.output / (target + (".exe" if self.windows else ""))


def current_platform():
    machine = host.machine().lower()
    if sys.platform == "darwin" and machine in {"arm64", "aarch64"}:
        return MACOS
    if sys.platform == "win32" and machine in {"amd64", "x86_64"}:
        return WINDOWS
    return None


def layout(platform=MACOS, work_dir=None):
    if platform not in PLATFORMS:
        raise ValueError("Unsupported browser platform")
    if work_dir is not None and not Path(work_dir).is_absolute():
        work_dir = REPOSITORY / "target/browser-engine" / work_dir
    root, work = checkout_paths(REPOSITORY, platform, work_dir)
    return Layout(platform, root, work)


def build_args(platform=MACOS, production=False):
    os_name, cpu = TARGETS[platform]
    arguments = ARGS.format(os=os_name, cpu=cpu)
    if production:
        return arguments.replace("cm_browser_gate_build = true", "cm_browser_gate_build = false")
    return arguments


def before_dchecks_off(arguments):
    """The same arguments as outputs configured before DCHECKs were turned off."""
    return arguments.replace(DCHECKS_OFF, "")


def add_arguments(parser):
    parser.add_argument("--platform", choices=PLATFORMS, default=current_platform(),
                        required=current_platform() is None,
                        help="Target platform; defaults to the current host")
    parser.add_argument("--work-dir", type=Path,
                        help="A direct child of target/browser-engine (default: the platform name)")
