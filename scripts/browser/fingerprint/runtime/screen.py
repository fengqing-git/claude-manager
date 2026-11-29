"""Compare native screen observations with an independently collected host baseline."""

from __future__ import annotations

import copy
import math

KIND = "cm-screen-native-v2"
BASELINE_KIND = "cm-native-screen-baseline-v1"
SCREEN_FIELDS = ("width", "height", "availWidth", "availHeight", "availLeft", "availTop")
MEDIA_FIELDS = {"deviceWidth", "deviceHeight", "resolution", "resolutionLower", "resolutionUpper",
                "width", "height", "widthLower", "widthUpper", "heightLower", "heightUpper",
                "landscape", "fullscreen", "gamutSrgb", "gamutP3", "gamutRec2020", "hdr", "color8"}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def number(value, positive=False):
    return type(value) in {int, float} and abs(value) <= 2**30 and math.isfinite(value) and (
        not positive or value > 0)


def box(value):
    return isinstance(value, dict) and set(value) == {"x", "y", "width", "height"} and all(
        number(value[key], key in {"width", "height"}) for key in value)


def validate_baseline(value):
    required = {"kind", "screen", "deviceScaleFactor", "pageZoom"}
    optional = {"contentBounds", "outerBounds", "viewportCss", "media"}
    require(isinstance(value, dict) and required <= value.keys() <= required | optional
            and value["kind"] == BASELINE_KIND, "An explicit versioned native host baseline is required")
    display = value["screen"]
    require(isinstance(display, dict) and set(SCREEN_FIELDS) <= display.keys()
            <= set(SCREEN_FIELDS) | {"colorDepth", "pixelDepth", "isExtended"}
            and all(type(display[key]) is int and number(display[key], key not in {"availLeft", "availTop"})
                    for key in SCREEN_FIELDS), "Invalid native display baseline")
    require(max(display[key] for key in SCREEN_FIELDS[:4]) <= 131072
            and display["availWidth"] <= display["width"]
            and display["availHeight"] <= display["height"], "Invalid native work area")
    for key in ("colorDepth", "pixelDepth"):
        require(key not in display or type(display[key]) is int and 0 < display[key] <= 128,
                "Invalid native color depth")
    require("isExtended" not in display or type(display["isExtended"]) is bool,
            "Invalid native display topology")
    require(number(value["deviceScaleFactor"], True) and value["deviceScaleFactor"] <= 64
            and number(value["pageZoom"], True) and value["pageZoom"] <= 16,
            "Invalid native backing scale or page zoom")
    for key in ("contentBounds", "outerBounds"):
        require(key not in value or box(value[key]), "Invalid native window bounds")
    if "viewportCss" in value:
        require(isinstance(value["viewportCss"], dict) and set(value["viewportCss"]) == {"width", "height"}
                and all(number(item, True) for item in value["viewportCss"].values()),
                "Invalid native frame CSS viewport")
    if "media" in value:
        require(isinstance(value["media"], dict) and value["media"].keys() <= MEDIA_FIELDS
                and all(type(item) is bool for item in value["media"].values()), "Invalid native media baseline")
    return value


def validate_snapshot(value, *, insecure_context=False):
    require(type(insecure_context) is bool, "An explicit capability context is required")
    require(isinstance(value, dict) and value.get("kind") == KIND and value.get("supported") is True
            and type(value.get("topLevel")) is bool, "An actual native-screen snapshot is required")
    display, window, media = (value.get(key) for key in ("screen", "window", "media"))
    require(isinstance(display, dict) and all(type(display.get(key)) is int and
            number(display[key], key not in {"availLeft", "availTop"}) for key in SCREEN_FIELDS),
            "Invalid observed native screen geometry")
    extended_available = type(display.get("isExtended")) is bool
    extended_unavailable = (insecure_context and "isExtended" not in display
                           and isinstance(value.get("screenDetails"), dict)
                           and value["screenDetails"].get("supported") is False)
    require(all(type(display.get(key)) is int and 0 < display[key] <= 128
                for key in ("colorDepth", "pixelDepth"))
            and (extended_available or extended_unavailable),
            "Invalid observed native display capabilities")
    require(isinstance(window, dict) and all(number(window.get(key), key in {
        "innerWidth", "innerHeight", "outerWidth", "outerHeight", "devicePixelRatio"})
        for key in ("innerWidth", "innerHeight", "outerWidth", "outerHeight", "screenX", "screenY",
                    "screenLeft", "screenTop", "devicePixelRatio")), "Invalid observed native window geometry")
    require(window["screenX"] == window["screenLeft"] and window["screenY"] == window["screenTop"],
            "Native window position aliases disagree")
    viewport = value.get("visualViewport")
    require(viewport is None or isinstance(viewport, dict) and all(number(viewport.get(key), True)
            for key in ("width", "height", "scale")) and all(number(viewport.get(key))
            for key in ("offsetLeft", "offsetTop")), "Invalid native visual viewport")
    required_media = {"deviceWidth", "deviceHeight", "resolutionLower", "resolutionUpper",
                      "widthLower", "widthUpper", "heightLower", "heightUpper"}
    require(isinstance(media, dict) and required_media <= media.keys()
            and all(media[key] is True for key in required_media), "Native CSS media queries disagree")
    css = value.get("cssViewport", {})
    require(isinstance(css, dict) and all(number(css.get(key), True) and abs(css[key] - window["inner" + key.title()]) <= 1
                for key in ("width", "height")), "CSS viewport units disagree with the native layout viewport")
    canvas = value.get("canvas", {})
    require(isinstance(canvas, dict) and type(canvas.get("executed")) is bool, "Explicit canvas sizing coverage is required")
    if canvas["executed"] and canvas.get("backing") is not None:
        size, pixels = canvas["backing"], canvas.get("pixelRead", {})
        require(isinstance(size, dict) and isinstance(pixels, dict)
                and all(type(size.get(key)) is int and 0 < size[key] <= 4096
                    and type(pixels.get(key)) is int and pixels[key] == size[key] for key in ("width", "height"))
                and type(pixels.get("byteLength")) is int
                and pixels["byteLength"] == size["width"] * size["height"] * 4,
                "Canvas backing and actual pixel readback disagree")
    return value


def validate_native_screen(snapshot, external_baseline=None, *, insecure_context=False):
    """The caller must bind this baseline to its process/window/nonce outside JavaScript."""
    value = validate_snapshot(snapshot, insecure_context=insecure_context)
    if external_baseline is None:
        return {"status": "not_verified", "reason": "external_native_baseline_missing"}
    expected = validate_baseline(external_baseline)
    if "contentBounds" not in expected:
        return {"status": "not_verified", "reason": "native_content_bounds_missing"}
    window, display, zoom = value["window"], value["screen"], expected["pageZoom"]
    checks = {"screen." + key: display.get(key) == item for key, item in expected["screen"].items()}
    checks["devicePixelRatio"] = abs(window["devicePixelRatio"] - expected["deviceScaleFactor"] * zoom) <= 0.00001
    require(all(checks.values()), "Observed screen or DPR differs from the external native baseline")
    viewport = value.get("visualViewport")
    if viewport is not None and (not isinstance(viewport, dict) or
            not number(viewport.get("scale"), True) or abs(viewport["scale"] - 1) > .001):
        return {"status": "not_verified", "reason": "pinch_zoom_not_covered"}
    for key in ("width", "height"):
        if value["topLevel"]:
            checks["content." + key] = abs(window["inner" + key.title()] * zoom - expected["contentBounds"][key]) <= zoom
        if "viewportCss" in expected:
            checks["frame." + key] = abs(window["inner" + key.title()] - expected["viewportCss"][key]) <= 1
    if "outerBounds" in expected:
        for actual, key in (("screenX", "x"), ("screenY", "y"), ("outerWidth", "width"), ("outerHeight", "height")):
            checks["outer." + key] = abs(window[actual] - expected["outerBounds"][key]) <= 1
    checks.update({"media." + key: value["media"].get(key) is item for key, item in expected.get("media", {}).items()})
    require(all(checks.values()), "Native viewport, window geometry, or CSS media differs from the external baseline")
    canvas = value["canvas"]
    if not canvas["executed"] or not all(isinstance(canvas.get(key), dict)
            for key in ("css", "devicePixelContentBox", "backing", "pixelRead")):
        return {"status": "not_verified", "reason": "native_canvas_pixel_size_missing"}
    require("error" not in canvas, "The native canvas sizing probe failed")
    ratio = expected["deviceScaleFactor"] * zoom
    for key, css_size in (("width", 96), ("height", 48)):
        require(canvas["css"].get(key) == css_size, "The native canvas CSS sizing fixture changed")
        pixels = canvas["devicePixelContentBox"].get(key)
        # Chromium snaps both painted edges; a fractional origin can change one pixel.
        checks["canvas." + key] = type(pixels) is int and (
            math.floor(css_size * ratio) <= pixels <= math.ceil(css_size * ratio)
            and canvas["backing"].get(key) == pixels)
    details = value.get("screenDetails", {})
    require(isinstance(details, dict), "Invalid native ScreenDetails coverage")
    if details.get("state") == "read":
        current, screens = details.get("currentScreen", {}), details.get("screens", [])
        require(isinstance(current, dict) and isinstance(screens, list)
                and all(isinstance(item, dict) for item in screens), "Invalid native ScreenDetails members")
        checks["screenDetails.geometry"] = all(current.get(key) == display[key] for key in SCREEN_FIELDS)
        checks["screenDetails.nativeScale"] = number(current.get("devicePixelRatio"), True) and abs(
            current["devicePixelRatio"] - expected["deviceScaleFactor"]) <= .00001
        checks["screenDetails.currentMember"] = isinstance(screens, list) and 0 < len(screens) <= 64 and any(
            all(item.get(key) == current.get(key) for key in (*SCREEN_FIELDS, "devicePixelRatio")) for item in screens)
    require(all(checks.values()), "Native canvas pixels or ScreenDetails disagree with the external host baseline")
    return {"status": "matched_external_baseline", "checks": checks,
            "baseline_provenance": "must_be_bound_by_native_driver",
            "canvas_pixel_rule": "integer edge snapping of CSS size times native backing scale times page zoom",
            "screen_details_scope": "current_display_only" if details.get("state") == "read" else "not_measured",
            "is_extended_coverage": "observed" if "isExtended" in display else "not_exposed_in_insecure_context",
            "iframe_viewport": "externally_matched" if value["topLevel"] or "viewportCss" in expected else "local_css_only"}


def validate_device_screen(device, observation):
    screen = observation.get("value", {})
    if observation.get("executed") is not True or screen.get("kind") != KIND:
        return
    legacy = device.get("screen")
    require(isinstance(legacy, dict), "The duplicate native device-screen observation is missing")
    for group, fields in (("screen", ("width", "height", "availWidth", "availHeight", "colorDepth", "pixelDepth")),
                          ("window", ("devicePixelRatio", "innerWidth", "innerHeight", "outerWidth", "outerHeight"))):
        require(all((type(legacy.get(key)) is int if group == "screen" else number(legacy.get(key), True))
                    and legacy[key] == screen[group][key] for key in fields),
                "Device and native screen observations disagree")


def account_identity_sample(value):
    result = copy.deepcopy(value)
    screen = result.get("screen", {})
    if screen.get("executed") is True and screen.get("value", {}).get("kind") == KIND:
        result["screen"] = {"executed": True, "value": {"kind": KIND, "supported": True}}
        device_screen = result.get("device", {}).get("screen")
        if isinstance(device_screen, dict):
            for key in ("width", "height", "availWidth", "availHeight", "colorDepth", "pixelDepth",
                        "devicePixelRatio", "innerWidth", "innerHeight", "outerWidth", "outerHeight"):
                device_screen.pop(key, None)
    return result


def validate_native_screen_details(snapshot, external_displays):
    value = validate_snapshot(snapshot)
    require(isinstance(external_displays, list) and 0 < len(external_displays) <= 64,
            "An independently collected native display list is required")
    for display in external_displays:
        require(isinstance(display, dict) and set(display) == {"screen", "deviceScaleFactor"},
                "Invalid external display-list entry")
        validate_baseline({"kind": BASELINE_KIND, "pageZoom": 1, **display})
    details = value.get("screenDetails", {})
    require(isinstance(details, dict), "Invalid native ScreenDetails coverage")
    if details.get("state") != "read":
        return {"status": "not_verified", "reason": "screen_details_permission_or_read_missing"}
    actual = details.get("screens")
    require(isinstance(actual, list) and len(actual) == len(external_displays),
            "ScreenDetails does not contain the actual native display count")
    remaining = list(actual)
    for expected in external_displays:
        match = next((index for index, observed in enumerate(remaining)
            if isinstance(observed, dict) and all(observed.get(key) == item
                for key, item in expected["screen"].items())
            and number(observed.get("devicePixelRatio"), True)
            and abs(observed["devicePixelRatio"] - expected["deviceScaleFactor"]) <= .00001), None)
        require(match is not None, "ScreenDetails differs from the actual native display topology")
        remaining.pop(match)
    return {"status": "matched_external_display_list", "displays": len(actual),
            "baseline_provenance": "must_be_bound_by_native_driver"}


def native_screen_changes(first, second):
    paths = []

    def compare(a, b, path):
        if a == b:
            return
        if isinstance(a, dict) and isinstance(b, dict):
            for key in sorted(a.keys() | b.keys()):
                compare(a.get(key), b.get(key), path + "." + key)
        else:
            paths.append(path)

    compare(first.get("screen"), second.get("screen"), "screen")
    compare(first.get("device", {}).get("screen"), second.get("device", {}).get("screen"), "device.screen")
    return {"raw_equal": not paths, "changed_paths": paths[:256],
            "changed_path_count": len(paths), "summary_truncated": len(paths) > 256,
            "raw_evidence_preserved": True}
