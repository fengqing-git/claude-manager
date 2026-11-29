#!/usr/bin/env python3
"""Run the real daemon browser adapter against an isolated authenticated SOCKS fixture."""

import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).parent / "gate"))
from controlled_proxy import ControlledProxy


def run(bundle, launcher, output, test_binary=None):
    command = ["cargo", "test", "--locked", "-p", "cm-daemon", "--lib", "native_core_runtime", "--", "--ignored", "--nocapture"]
    if test_binary is not None:
        test_binary = test_binary.resolve(strict=True)
        if (test_binary.parent != ROOT / "target/debug/deps" or not test_binary.is_file()
                or not re.fullmatch(r"cm_daemon-[0-9a-f]+", test_binary.name)):
            raise ValueError("Expected the dedicated local cm-daemon test binary")
        command = [str(test_binary), "native_core_runtime", "--ignored", "--nocapture"]
    if output.exists() or output.is_symlink():
        raise ValueError("A new private evidence directory is required")
    output.mkdir(mode=0o700)
    result = {"completed": False, "browser_passed": False}
    with ControlledProxy() as proxy:
        config = {"bundle": str(bundle.resolve(strict=True)), "launcher": str(launcher.resolve(strict=True)),
                  "output": str(output.resolve()), "proxy_port": proxy.port,
                  "username": proxy.username.decode(), "password": proxy.password.decode()}
        path = output / "private-config.json"
        descriptor = os.open(path, os.O_CREAT | os.O_EXCL | os.O_WRONLY | os.O_NOFOLLOW, 0o600)
        with os.fdopen(descriptor, "w") as stream:
            json.dump(config, stream)
        environment = dict(os.environ, BROWSER_NATIVE_CONFIG=str(path), CARGO_INCREMENTAL="0")
        with (output / "rust-runtime.log").open("xb") as log:
            status = subprocess.run(command,
                                    cwd=ROOT, env=environment, stdout=log, stderr=subprocess.STDOUT, check=False)
        result.update(completed=True, browser_passed=status.returncode == 0, returncode=status.returncode)
    result["proxy"] = proxy.report
    (output / "result.json").write_text(json.dumps(result, indent=2) + "\n")
    print(json.dumps(result))
    return 0 if result["browser_passed"] else 1


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bundle", type=Path, required=True)
    parser.add_argument("--launcher", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--test-binary", type=Path)
    arguments = parser.parse_args()
    raise SystemExit(run(arguments.bundle, arguments.launcher, arguments.output, arguments.test_binary))
