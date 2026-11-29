"""Ordered product recipes: shared layers first, then each platform's own layer."""

from pathlib import Path

from bootstrap import control_session, devtools, managed_proxy, windows_control, windows_crash
from bootstrap import windows_direct_network, windows_elevation
from bootstrap import windows_geolocation, windows_host_state, windows_launch
from bootstrap import windows_regional, windows_shell
from bootstrap import windows_import, windows_integration, windows_notifications
from bootstrap import windows_policy, windows_webauthn
from fingerprint import build_edits, common_profile, startup_configuration, versioned_profile
from fingerprint import generate_patch as fingerprint_sources
from fingerprint.canvas import patch as canvas_profile
from fingerprint.canvas_transfer import patch as canvas_transfer
from fingerprint.canvas_transfer import wiring as canvas_transfer_wiring
from fingerprint.device import patch as device_profile
from fingerprint.media import wiring as media_wiring
from fingerprint.media.browser import patch as media_browser
from fingerprint.media.common import patch as media_common
from fingerprint.media.renderer import patch as media_renderer
from fingerprint.rendering import patch as rendering_profile
from fingerprint.rendering import windows_patch as windows_fonts
from fingerprint.screen import patch as screen_profile
from local_services import patch as local_services
from profile_crypto import patch as profile_crypto
from profile_crypto import windows_patch as windows_profile_crypto
from network import windows_mdns, windows_p2p

HERE = Path(__file__).resolve().parent
MACOS = "macos-arm64"
WINDOWS = "windows-x64"
PLATFORMS = (MACOS, WINDOWS)
BOOTSTRAP_ADDITIONS = ("cm_browser_config.cc", "cm_browser_config.h",
                       "cm_browser_config_test.cc", "cm_browser_mode.h",
                       "cm_browser_geolocation.cc", "cm_browser_geolocation.h",
                       "cm_browser_geolocation_test.cc")
SHARED_RECIPES = (control_session, common_profile, versioned_profile, device_profile, rendering_profile,
                  screen_profile, canvas_profile, media_browser, media_renderer,
                  canvas_transfer, build_edits, media_wiring, canvas_transfer_wiring, managed_proxy,
                  startup_configuration)
# macOS-only edits (controlled spawn, Seatbelt, Cocoa first-frame diagnostics)
# live in macos_spawn_patch.py, which runs after this layer.
PLATFORM_RECIPES = {
    MACOS: (),
    WINDOWS: (windows_geolocation, windows_regional, windows_p2p, windows_mdns, windows_control,
              windows_shell, windows_crash, windows_host_state, windows_direct_network,
              windows_launch, windows_policy, windows_webauthn, windows_notifications,
              windows_integration, windows_import, windows_fonts, windows_elevation),
}
CONTROL_RECIPES = (devtools, local_services)


def read(path):
    return Path(path).read_text(encoding="utf-8")


def additions(platform=MACOS):
    """New files owned by the product layer; Windows adds and removes only its own."""
    result = {"chrome/common/" + name: read(HERE / "bootstrap" / name)
              for name in BOOTSTRAP_ADDITIONS}
    result.update({destination: read(HERE / "fingerprint" / name)
                   for name, destination in fingerprint_sources.ADDITIONS.items()})
    for module in (device_profile, rendering_profile, screen_profile, media_common,
                   media_browser, media_renderer, canvas_transfer):
        result.update({destination: read(path) for destination, path in module.ADDITIONS.items()})
    result.update(canvas_transfer_wiring.ADDITIONS)
    result.update({destination: read(path) for destination, path in devtools.ADDITIONS.items()})
    result.update({destination: read(path) for destination, path in local_services.ADDITIONS.items()})
    result.update({destination: read(path) for destination, path in profile_crypto.ADDITIONS.items()})
    if platform == WINDOWS:
        for destination in windows_profile_crypto.EXCLUDED:
            del result[destination]
        for module in (windows_fonts, windows_profile_crypto):
            result.update({destination: read(path) for destination, path in module.ADDITIONS.items()})
    return result


def recipes(platform):
    if platform not in PLATFORMS:
        raise ValueError("Unsupported product platform")
    result = SHARED_RECIPES + PLATFORM_RECIPES[platform] + CONTROL_RECIPES
    return result + ((profile_crypto,) if platform == MACOS else (windows_profile_crypto,))


def paths(platform):
    return sorted(set(additions(platform)) | {path for recipe in recipes(platform) for path in recipe.PATHS})
