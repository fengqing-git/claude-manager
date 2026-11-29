"""Parse the generated native hook scripts without running browser APIs."""

import json
from pathlib import Path
import re
import shutil
import subprocess
import unittest

from .probes import sample_source

RUST = Path(__file__).resolve().parents[4] / "crates/cm-daemon/src/browser/native"


def raw_literal(name):
    source = (RUST / ("acceptance_test_fingerprint" + name + ".rs")).read_text()
    return re.findall(r'r#"([\s\S]*?)"#', source)


def expand_format(value, positional=(), **named):
    result, cursor, index = [], 0, 0
    while cursor < len(value):
        if value[cursor:cursor + 2] in {"{{", "}}"}:
            result.append(value[cursor])
            cursor += 2
        elif value[cursor] == "{":
            end = value.index("}", cursor)
            key = value[cursor + 1:end]
            if key:
                result.append(named[key])
            else:
                result.append(positional[index])
                index += 1
            cursor = end + 1
        elif value[cursor] == "}":
            raise ValueError("Unescaped native Rust format closing brace")
        else:
            result.append(value[cursor])
            cursor += 1
    if index != len(positional):
        raise ValueError("Unused native Rust format argument")
    return "".join(result)


class NativeScriptTests(unittest.TestCase):
    def test_native_driver_service_permission_and_oop_templates_have_valid_javascript(self):
        executable = shutil.which("node")
        if executable is None:
            self.skipTest("Node.js is required for syntax-only verification")
        sample = sample_source({"fonts": True, "speech": True, "media": True})
        service_literals = raw_literal("_service")
        scripts = {
            "service-body": expand_format(service_literals[0], (sample, '{"speak":false}')),
            "service-registration": service_literals[1].replace("__SCRIPT__", json.dumps("https://example.com/__cm_fingerprint/owned/worker.js"))
                .replace("__SCOPE__", json.dumps("https://example.com/__cm_fingerprint/owned/")),
            "permissions": expand_format(raw_literal("")[0], (json.dumps(["local-fonts", "camera", "microphone"]),)),
            "oop-document": raw_literal("_oop")[0].replace("__URL__", json.dumps("https://example.org/?cm_fingerprint=owned")),
            "activation-frame": raw_literal("_probe")[0].replace("__NAME__", json.dumps("cm-fingerprint-owned")),
            "async-driver": expand_format(raw_literal("_fetch")[0], STATE="globalThis.__cmFingerprintNative", expression="Promise.resolve({ok:true})"),
        }
        for name, value in scripts.items():
            with self.subTest(name=name):
                result = subprocess.run([executable, "--check"], input=value, text=True, capture_output=True, timeout=10)
                self.assertEqual(result.returncode, 0, result.stderr)


if __name__ == "__main__":
    unittest.main()
