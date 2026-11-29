"""Compose the existing probes once, without exceeding private CDP limits."""

from __future__ import annotations

import hashlib
from pathlib import Path

from .config import encoded
from .compact import compact_script

HERE = Path(__file__).resolve().parent
FINGERPRINT = HERE.parent


def source(path, bound):
    data = path.read_bytes()
    if not 0 < len(data) <= bound:
        raise ValueError("Fingerprint probe source exceeded its fixed bound")
    return data.decode("utf-8")


def substitute(text, token, replacement):
    if text.count(token) != 1:
        raise ValueError("Fingerprint source integration anchor changed")
    return text.replace(token, replacement)


def rendering_source():
    value = source(FINGERPRINT / "rendering/probe.js", 24576).strip()
    value = substitute(value, "  const samples = [", "  if (options.fonts === true) {\n  const samples = [")
    value = substitute(value, 'output.speech.supported = typeof speechSynthesis === "object";',
                       '''} else {
    output.textMetrics = [];
    output.fontPolicy = { executed: false, reason: "not_opted_in" };
    output.dom = { executed: false, reason: "not_opted_in" };
    output.svg = { executed: false, reason: "not_opted_in" };
  }
  output.speech.supported = options.speech === true && typeof speechSynthesis === "object";''')
    return substitute(value,
                      'output.media.supported = typeof navigator.mediaDevices?.enumerateDevices === "function";',
                      'output.media.supported = options.media === true && typeof navigator.mediaDevices?.enumerateDevices === "function";')


def validate_modes(modes):
    if set(modes) != {"fonts", "speech", "media"} or any(type(value) is not bool for value in modes.values()):
        raise ValueError("Explicit bounded fingerprint modes are required")


def sample_source(options):
    """Return an async function expression for test-only CDP/Worker contexts."""
    validate_modes(options)
    screen = FINGERPRINT / "screen/probe.js"
    screen_source = source(screen, 16384) if screen.is_file() else ""
    sample = source(HERE / "sample.js", 8192).strip()
    sample = substitute(sample, "__CM_DEVICE_SOURCE__", compact_script(source(FINGERPRINT / "device/probe.js", 32768)))
    sample = substitute(sample, "__CM_RENDERING_SOURCE__", compact_script(rendering_source()))
    sample = substitute(sample, "__CM_SCREEN_SOURCE__", compact_script(screen_source) if screen_source else "")
    for key, path in (("CANVAS", "canvas/probe.js"), ("AUDIO", "audio/probe.js")):
        sample = substitute(sample, "__CM_" + key + "_SOURCE__",
                            compact_script(source(FINGERPRINT / path, 16384)))
    sample = substitute(sample, "__CM_DEFAULT_OPTIONS__", encoded(options).decode("utf-8"))
    if len(sample.encode("utf-8")) > 65536:
        raise ValueError("Standalone fingerprint sample exceeds the private source bound")
    return sample


def expression(modes):
    value = substitute(source(HERE / "realms.js", 16384), "__CM_FINGERPRINT_SAMPLE__", sample_source(modes))
    return substitute(value, "__CM_FINGERPRINT_OPTIONS__", encoded(modes).decode("utf-8"))


def combine(legacy, modes):
    value = "(async()=>{const [legacy,extended]=await Promise.all([(" + compact_script(legacy) + "),(" + expression(modes) + ")]);return {legacy,extended};})()"
    return compact_script(value)


def source_hashes():
    names = ["runtime/sample.js", "runtime/realms.js", "runtime/probes.py", "runtime/config.py",
             "runtime/validation.py", "runtime/screen.py", "runtime/glyphs.py", "runtime/evidence.py", "runtime/proofs.py", "runtime/font_fixture.py",
             "runtime/compact.py", "runtime/compact_probe.mjs", "runtime/readback.py",
             "runtime/readback_canvas.py", "runtime/readback_audio.py", "canvas/probe.js", "audio/probe.js",
             "runtime/readback_evidence.py", "runtime/gpu_validation.py",
             "runtime/canvas_precision.py",
             "runtime/media_assets.py", "runtime/media_validation.py", "runtime/media_audio.py",
             "runtime/media_processed.py", "runtime/media_lifecycle.py",
             "runtime/media_png.py", "runtime/media_video.py", "runtime/media_clock.py", "runtime/media_summary.py", "media/renderer/probe.js",
             "runtime/transfer_assets.py", "runtime/transfer_observation.py",
             "canvas_transfer/probe.js", "canvas_transfer/validate.py", "canvas_transfer/validate_pixels.py",
             "canvas_transfer/validate_hdr.py",
             "device/probe.js", "rendering/probe.js"]
    if (FINGERPRINT / "screen/probe.js").is_file():
        names.append("screen/probe.js")
    return {name: hashlib.sha256((FINGERPRINT / name).read_bytes()).hexdigest() for name in names}
