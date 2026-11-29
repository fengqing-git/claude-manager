#!/usr/bin/env python3
"""Serve dedicated native fingerprint fixtures for the ignored Rust acceptance test.

This command never launches a browser. It preserves original storage, sandbox,
proxy, and lifecycle checks and records additional real browser API observations.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import signal
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE / "gate"))
sys.path.insert(0, str(HERE / "windows-runtime/canary"))

from native_acceptance import create_output, expressions
from native_acceptance_fixture import AcceptanceFixture
from fingerprint.runtime.config import write_config
from fingerprint.runtime.evidence import fixture_type
from fingerprint.runtime.font_fixture import copy_font
from fingerprint.runtime.probes import combine, sample_source, source_hashes
from fingerprint.runtime.media_assets import write_media_asset
from fingerprint.runtime.transfer_assets import write_asset as write_transfer_asset


def configuration(arguments, fixture):
    canary = fixture.output / "native-write-canary.txt"
    with canary.open("x", encoding="utf-8") as stream:
        stream.write("This dedicated existing file is only a sandbox-policy query target.\n")
    value = {"version": 1, "bundle": str(arguments.bundle.resolve(strict=True)),
             "launcher": str(arguments.launcher.resolve(strict=True)), "output": str(fixture.output),
             "control": str(fixture.control), "origin": fixture.origin, "local_origin": fixture.local_origin,
             "proxy_port": fixture.proxy.port, "username": fixture.proxy.username.decode(),
             "password": fixture.proxy.password.decode(), "canary": str(canary),
             "packet_capture_gate": arguments.packet_capture_gate,
             **expressions(fixture.canary.configuration())}
    value["probe_expression"] = combine(value["probe_expression"], fixture.fingerprint_modes)
    return value


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bundle", type=Path, required=True)
    parser.add_argument("--launcher", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--timeout", type=int, default=1800)
    parser.add_argument("--packet-capture-gate", action="store_true")
    parser.add_argument("--fonts", action="store_true", help="Opt in to font policy and multilingual layout measurements")
    parser.add_argument("--speech", action="store_true", help="Opt in to real local voice aliases and muted start/end testing")
    parser.add_argument("--media", action="store_true", help="Opt in to enumeration and attested fake-device capture; never real camera/mic")
    parser.add_argument("--virtual-media", action="store_true", help="Require attested fixed virtual capture through a separate private media source")
    parser.add_argument("--canvas-transfers", action="store_true", help="Require actual Canvas/ImageBitmap/VideoFrame/Worker transfer isolation")
    parser.add_argument("--font-fixture", type=Path, help="Explicit pinned WOFF fixture for exact same-origin CDP fulfillment")
    arguments = parser.parse_args()
    if sys.platform != "darwin" or not 60 <= arguments.timeout <= 7200:
        raise ValueError("A bounded dedicated native macOS session is required")
    if arguments.font_fixture is not None and not arguments.fonts:
        raise ValueError("An owned remote font fixture requires explicit --fonts opt-in")
    if arguments.virtual_media and not arguments.media:
        raise ValueError("--virtual-media requires explicit --media")
    os.umask(0o077)
    output = create_output(arguments.output)
    marker = output / ".cm-native-acceptance.json"
    with marker.open("x", encoding="utf-8") as stream:
        stream.write('{"owner":"claude-manager/native-acceptance-v1"}\n')
    modes = {name: getattr(arguments, name) for name in ("fonts", "speech", "media")}
    font = copy_font(arguments.font_fixture, output)
    fixture = fixture_type(AcceptanceFixture)(output, modes)
    cancelled = False

    def cancel(_signal, _frame):
        nonlocal cancelled
        cancelled = True
        fixture.finished.set()

    previous_signal = signal.signal(signal.SIGTERM, cancel)
    try:
        fixture.start()
        standalone = sample_source(modes)
        sample_path = output / "fingerprint-sample.js"
        with sample_path.open("x", encoding="utf-8") as stream:
            stream.write(standalone)
        media = write_media_asset(output, modes, arguments.virtual_media)
        transfer = write_transfer_asset(output, arguments.canvas_transfers)
        config, size = write_config(output, configuration(arguments, fixture))
        manifest = {"version": 1, "readback_profile_version": 2, "modes": modes, "private_config_bytes": size,
                    "private_config_limit": 65536, "source_sha256": source_hashes(),
                    "sample_source_sha256": hashlib.sha256(standalone.encode()).hexdigest(),
                    "sample_source_bytes": len(standalone.encode()),
                    "native_bundle_main": str((arguments.bundle.resolve(strict=True) /
                        "Chromium.app/Contents/MacOS/Chromium").resolve(strict=True)),
                    **font, "native_fake_device_attestation": False,
                    "core_launched": False, "production_accounts_touched": False}
        manifest.update(media)
        manifest.update(transfer)
        manifest["runner_sha256"] = hashlib.sha256(Path(__file__).read_bytes()).hexdigest()
        fixture.evidence.manifest = manifest
        fixture.evidence.save("fingerprint-manifest.json", manifest)
        base_sources = ("native_acceptance.py", "native_acceptance_fixture.py", "native_acceptance_proxy.py",
                        "native_acceptance_evidence.py", "native_packet_capture.py", "native_packet_capture_root.py",
                        "gate/probe.js", "gate/sample.js", "gate/site_storage.js", "gate/controlled_proxy.py")
        fixture.evidence.save("fixture-sources.json", {
            name: hashlib.sha256((HERE / name).read_bytes()).hexdigest() for name in base_sources})
        print(json.dumps({"configuration": str(config), "output": str(output),
                          "sample_source": str(sample_path), "configuration_bytes": size,
                          "rust_test": "native_account_acceptance", "modes": modes,
                          "core_launched": False, "full_fingerprint_acceptance_passed": False}), flush=True)
        if not fixture.finished.wait(arguments.timeout):
            raise TimeoutError("The native fingerprint test did not complete; raw evidence is retained")
        if cancelled:
            raise InterruptedError("The dedicated fingerprint fixture was cancelled; evidence is retained")
        if not fixture.finished_successfully:
            raise RuntimeError("The fingerprint fixture did not complete successfully")
    finally:
        try:
            fixture.close()
        finally:
            signal.signal(signal.SIGTERM, previous_signal)


if __name__ == "__main__":
    main()
