"""Offline native evidence contracts; no process or device is opened."""

import copy
from pathlib import Path
import tempfile
import unittest

from .font_fixture import copy_font
from .proofs import (validate_attestation, validate_captured_proof, validate_font_proof, validate_oop_proof,
                     validate_permissions, validate_service_proof)

ACCOUNT = "12345678-1234-1234-1234-123456789abc"
NONCE = "1" * 32
ROOT = Path("/private/cm-fingerprint-fixture")
EXE = "/private/core/Chromium.app/Contents/MacOS/Chromium"
MANIFEST = {"sample_source_sha256": "a" * 64, "native_bundle_main": EXE, "font_fixture_sha256": "b" * 64}


def identity(pid=42, executable=EXE):
    return {"pid": pid, "startTimeUs": 123456, "executable": executable, "processGroup": pid}


def attestation():
    return {"version": 1, "diagnosticNative": True, "fakeMedia": True, "sandboxValidated": True,
            "browserIdentity": identity(), "privateSampleSha256": "a" * 64,
            "profile": str(ROOT / ACCOUNT / "browser"), "profileVerified": True,
            "nativeFlags": {"fakeDevice": True, "noSandboxAbsent": True, "remoteDebuggingPipe": True}}


def renderer(pid):
    path = "/private/core/Chromium.app/Contents/Frameworks/Chromium Helper (Renderer).app/Contents/MacOS/Chromium Helper (Renderer)"
    return {"identity": identity(pid, path), "sandboxed": True, "outboundDenied": True, "fileWriteDenied": True}


def oop_proof():
    return {"version": 1, "nonce": NONCE, "origin": "https://example.org",
            "url": "https://example.org/?cm_fingerprint=" + NONCE,
            "mainTargetId": "MAIN", "iframeTargetId": "CHILD", "mainFrameId": "MAINFRAME", "frameId": "CHILDFRAME",
            "mainOrigin": "https://example.com", "frameTreeLinked": True, "targetType": "iframe", "attached": True,
            "documentFulfilled": True, "rendererIdentities": [renderer(100), renderer(101)], "targetPidAttributed": False}


class NativeProofTests(unittest.TestCase):
    def test_captured_repeat_requires_fresh_native_permission_proof_and_no_new_realms(self):
        modes = {"fonts": False, "speech": False, "media": False}
        permissions = {"version": 1, "origin": "https://example.com", "settings": {}, "queries": {},
                       "speechUserGesture": True, "userActivation": True, "documentVisible": True}
        value = {"version": 1, "captureGateActive": True, "scope": "repeat_same_origin_main_only",
                 "newWorkerOrIframeCreated": False, "attestation": attestation(), "permissions": permissions, "fontProof": None}
        validate_captured_proof(value, MANIFEST, ROOT, ACCOUNT, modes)
        for change in ({"captureGateActive": False}, {"newWorkerOrIframeCreated": True}, {"scope": "all_processes"}):
            with self.assertRaises(ValueError):
                validate_captured_proof({**value, **change}, MANIFEST, ROOT, ACCOUNT, modes)

    def test_attestation_rejects_command_lines_wrong_profiles_and_missing_native_flags(self):
        value = attestation()
        validate_attestation(value, MANIFEST, ROOT, ACCOUNT)
        for change in ({"commandLine": "must never be persisted"}, {"profile": "/private/production/browser"},
                       {"fakeMedia": False}, {"privateSampleSha256": "c" * 64}):
            with self.assertRaises(ValueError):
                validate_attestation({**value, **change}, MANIFEST, ROOT, ACCOUNT)

    def test_permission_grant_must_match_actual_query_and_explicit_modes(self):
        modes = {"fonts": True, "speech": True, "media": True}
        permissions = {"local-fonts": "granted", "camera": "granted", "microphone": "granted"}
        value = {"version": 1, "origin": "https://example.com", "settings": permissions,
                 "queries": dict(permissions), "speechUserGesture": True, "userActivation": True, "documentVisible": True}
        validate_permissions(value, modes)
        changed = copy.deepcopy(value)
        changed["queries"]["camera"] = "prompt"
        with self.assertRaises(ValueError):
            validate_permissions(changed, modes)
        with self.assertRaises(ValueError):
            validate_permissions(value, {"fonts": False, "speech": False, "media": False})

    def test_service_worker_proof_requires_fulfillment_activation_and_unregister(self):
        scope = "https://example.com/__cm_fingerprint/" + NONCE + "/"
        value = {"version": 1, "nonce": NONCE, "scope": scope, "script": scope + "worker.js",
                 "fulfilledRequests": 1, "activated": True, "unregistered": True,
                 "privateSampleSha256": "a" * 64, "scriptSha256": "f" * 64}
        validate_service_proof(value, MANIFEST)
        for change in ({"activated": False}, {"unregistered": False}, {"fulfilledRequests": 0}, {"nonce": 1}):
            with self.assertRaises(ValueError):
                validate_service_proof({**value, **change}, MANIFEST)

    def test_oop_requires_real_iframe_target_link_and_two_verified_native_renderers(self):
        value = oop_proof()
        validate_oop_proof(value, MANIFEST)
        for change in ({"targetType": "page"}, {"iframeTargetId": "MAIN"}, {"frameTreeLinked": False},
                       {"origin": "https://example.com"}, {"rendererIdentities": [renderer(100)]},
                       {"rendererIdentities": [renderer(100), renderer(100)]}):
            with self.assertRaises(ValueError):
                validate_oop_proof({**value, **change}, MANIFEST)

    def test_font_proof_is_tied_to_explicit_fixture_bytes(self):
        value = {"version": 1, "nonce": NONCE, "url": "https://example.com/__cm_fingerprint/" + NONCE + "/font.woff",
                 "fontSha256": "b" * 64, "fulfilledRequests": 1, "cacheControlNoStore": True}
        validate_font_proof(value, MANIFEST)
        for change in ({"fulfilledRequests": 0}, {"fontSha256": "c" * 64}, {"cacheControlNoStore": False}):
            with self.assertRaises(ValueError):
                validate_font_proof({**value, **change}, MANIFEST)

    def test_font_copy_requires_real_bounded_woff_and_never_follows_symlinks(self):
        with tempfile.TemporaryDirectory() as temporary:
            output = Path(temporary)
            source = output / "Ahem.woff"
            source.write_bytes(b"wOFF" + b"\0" * 40)
            value = copy_font(source, output)
            self.assertEqual(value["font_fixture_bytes"], 44)
            self.assertEqual((output / "fingerprint-font.woff").stat().st_mode & 0o777, 0o600)
            linked = output / "linked.woff"
            linked.symlink_to(source)
            with self.assertRaises(OSError):
                copy_font(linked, output)
            source.write_bytes(b"not a font")
            with self.assertRaises(ValueError):
                copy_font(source, output)


if __name__ == "__main__":
    unittest.main()
