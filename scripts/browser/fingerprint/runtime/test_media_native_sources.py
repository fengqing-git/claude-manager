"""Parse private media scripts and constrain diagnostic permission routing offline."""

import json
import shutil
import subprocess
import unittest

from .test_native_sources import RUST, raw_literal


class NativeMediaSourceTests(unittest.TestCase):
    def test_owned_same_origin_and_oop_iframe_scripts_are_valid_and_scope_permissions(self):
        executable = shutil.which("node")
        self.assertIsNotNone(executable)
        scripts = raw_literal("_media_frame") + raw_literal("_oop") + raw_literal("_media_lifecycle")
        self.assertGreaterEqual(len(scripts), 2)
        for index, source in enumerate(scripts):
            source = source.replace("__NAME__", json.dumps("cm-media-owned"))
            source = source.replace("__ALLOW__", json.dumps("camera https://example.org; microphone https://example.org; geolocation 'none'"))
            source = source.replace("__URL__", json.dumps("https://example.org/?cm_fingerprint=owned"))
            source = source.replace("__NONCE__", json.dumps("c" * 32)).replace("__STAGE__", json.dumps("revoke_ready"))
            source = source.replace("__SAMPLE__", "async function privateSample(){return {}}")
            source = source.replace("__OPTIONS__", json.dumps({"fakeMediaAttested": True, "lifecycleNonce": "c" * 32}))
            with self.subTest(index=index):
                checked = subprocess.run([executable, "--check"], input=source,
                    text=True, capture_output=True, timeout=10)
                self.assertEqual(checked.returncode, 0, checked.stderr)
                self.assertNotIn("__ALLOW__", source)

    def test_oop_grant_precedes_baseline_and_cleanup_resets_partial_grants(self):
        source = (RUST / "acceptance_test_fingerprint_oop.rs").read_text()
        self.assertLess(source.index('reset_media_permissions = true'), source.index('media::oop_permissions(cdp, "granted")'))
        self.assertLess(source.index('media::oop_permissions(cdp, "granted")'), source.index('let expression = format!'))
        outcome_end = source.index('}.await;\n    let permissions_reset')
        self.assertGreater(source.index('media::oop_permissions(cdp, "prompt")'), outcome_end)
        self.assertLess(source.index('let permissions_reset'), source.index('let detached'))

    def test_virtual_media_hooks_do_not_relax_global_browser_security(self):
        sources = [(RUST / ("acceptance_test_fingerprint" + name + ".rs")).read_text()
                   for name in ("_media", "_media_frame", "_oop", "_media_lifecycle")]
        combined = "\n".join(sources)
        for forbidden in ("Page.setBypassCSP", "disable-web-security", "grantUniversalAccess", "claude.ai", "anthropic.com"):
            self.assertNotIn(forbidden, combined)
        self.assertIn('"allowUnsafeEvalBlockedByCSP":false', sources[3])
        self.assertIn('"origin":"https://example.com","embeddedOrigin":"https://example.org"', sources[0])
        self.assertIn('"Browser.setPermission"', sources[0])
        self.assertNotIn('"Browser.grantPermissions"', sources[0])

    def test_private_lifecycle_gate_has_no_synthetic_permission_or_track_events(self):
        from pathlib import Path
        probe = (Path(__file__).resolve().parents[1] / "media/renderer/probe.js").read_text()
        for forbidden in ("dispatchEvent", "Object.defineProperty", "setBypassCSP", "prototype.getSettings"):
            self.assertNotIn(forbidden, probe)
        natural = probe[probe.index("const naturalEOF ="):probe.index("const handshake =")]
        self.assertNotIn(".stop(", natural)
        source = (RUST / "acceptance_test_fingerprint_media_lifecycle.rs").read_text()
        self.assertIn('"embeddedOrigin":origin', source)
        self.assertIn('"privateCleanup"', source)
        self.assertIn('"cleanupActions"', source)


if __name__ == "__main__":
    unittest.main()
