"""Exercise media evidence wiring with synthetic proof fixtures and private files only."""

import copy
import hashlib
import json
from pathlib import Path
import sys
import tempfile
import unittest

HERE = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(HERE / "gate"))
sys.path.insert(0, str(HERE / "windows-runtime/canary"))

from .evidence import RuntimeEvidence
from .media_assets import MEDIA_FILE, MEDIA_EVIDENCE_LIMIT, PREFIX
from .test_media_fixtures import manifest, observation, proofs

ACCOUNT = "00000000-0000-0000-0000-000000000001"
CONTEXTS = {"main": "virtualMediaMain", "iframe": "virtualMediaIframe", "oopif": "virtualMediaOop"}


class RetainedEvidence:
    def __init__(self, root):
        self.root = root

    def save(self, _name, _value):
        raise AssertionError("New media observations must use their separate compact writer")


class MediaEvidenceTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.sample = observation()

    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name).resolve()
        self.root.chmod(0o700)
        data = (PREFIX + "return {};}").encode()
        self.path = self.root / MEDIA_FILE
        self.path.write_bytes(data); self.path.chmod(0o600)
        self.manifest = {**manifest(), "media_source_sha256": hashlib.sha256(data).hexdigest(),
                         "media_source_bytes": len(data)}
        self.evidence = RuntimeEvidence(RetainedEvidence(self.root), self.manifest["modes"])
        self.evidence.manifest = self.manifest
        self.evidence.rounds[(ACCOUNT, 1)] = {}
        for name, value in proofs().items():
            self.evidence.proofs[(ACCOUNT, 1, name)] = copy.deepcopy(value)

    def request(self, role="main"):
        value = copy.deepcopy(self.sample) if role == "main" else observation(role=role)
        value["native"]["privateMediaSampleSha256"] = self.manifest["media_source_sha256"]
        return {"v": 1, "op": "fingerprint_context", "account": ACCOUNT, "phase": 1,
                "context": CONTEXTS[role], "value": value}

    def test_actual_raw_is_saved_compactly_and_replay_is_refused(self):
        request = self.request()
        result = self.evidence.context(request)
        self.assertTrue(result["virtualMediaPassed"])
        target = self.root / f"fingerprint-context-{ACCOUNT}-1-virtualMediaMain.json"
        data = target.read_bytes()
        self.assertEqual(json.loads(data), request["value"])
        self.assertLess(len(data), MEDIA_EVIDENCE_LIMIT)
        self.assertEqual(target.stat().st_mode & 0o777, 0o600)
        self.assertNotIn(b"\n  ", data)
        before = hashlib.sha256(data).hexdigest()
        with self.assertRaisesRegex(ValueError, "replayed"):
            self.evidence.context(request)
        self.assertEqual(hashlib.sha256(target.read_bytes()).hexdigest(), before)

    def test_prior_real_round_native_flags_permissions_and_oop_proof_are_required(self):
        for missing in ("round", "attestation", "permissions", "oopProof"):
            evidence = RuntimeEvidence(RetainedEvidence(self.root), self.manifest["modes"])
            evidence.manifest = self.manifest
            evidence.rounds = {} if missing == "round" else dict(self.evidence.rounds)
            evidence.proofs = {key: value for key, value in self.evidence.proofs.items() if key[2] != missing}
            request = self.request("oopif")
            target = self.root / f"fingerprint-context-{ACCOUNT}-1-virtualMediaOop.json"
            with self.subTest(missing=missing), self.assertRaises(ValueError): evidence.context(request)
            if target.exists(): target.unlink()
        self.assertFalse(self.evidence.media_samples)

    def test_missing_or_changed_private_source_preserves_failure_but_cannot_verify(self):
        for failure in ("missing", "mismatch"):
            evidence = RuntimeEvidence(RetainedEvidence(self.root), self.manifest["modes"])
            evidence.manifest, evidence.rounds, evidence.proofs = self.manifest, self.evidence.rounds, self.evidence.proofs
            if failure == "missing": self.path.unlink()
            else: self.path.write_text(PREFIX + "return {changed:1};}"); self.path.chmod(0o600)
            request = self.request("main" if failure == "missing" else "iframe")
            with self.subTest(failure=failure), self.assertRaises(ValueError): evidence.context(request)
            self.assertFalse(evidence.media_samples)
            self.assertTrue((self.root / f"fingerprint-context-{ACCOUNT}-1-{request['context']}.json").exists())

    def test_optional_api_gaps_are_retained_and_never_reported_as_a_media_pass(self):
        request = self.request()
        payload = request["value"]["sample"]["value"]
        payload["audioFrames"] = {"status": "not_exposed"}
        payload.pop("audioStop")
        result = self.evidence.context(request)
        self.assertTrue(result["saved"])
        self.assertFalse(result["virtualMediaPassed"])
        self.assertIn("audio_frames:not_exposed", result["coverageGaps"])
        self.assertFalse(self.evidence.media_samples[(ACCOUNT, 1, "virtualMediaMain")]["ready"])

    def test_byte_bounded_structural_failure_preserves_raw_without_accepting_it(self):
        request = self.request()
        extra = {}
        for _ in range(20):
            extra = {"nested": extra}
        request["value"]["sample"]["extra"] = extra
        with self.assertRaisesRegex(ValueError, "structure exceeded"):
            self.evidence.context(request)
        target = self.root / f"fingerprint-context-{ACCOUNT}-1-virtualMediaMain.json"
        self.assertEqual(json.loads(target.read_bytes()), request["value"])
        self.assertLess(target.stat().st_size, MEDIA_EVIDENCE_LIMIT)
        self.assertEqual(target.stat().st_mode & 0o777, 0o600)
        self.assertFalse(self.evidence.media_samples)

    def test_new_context_limit_accounts_for_all_seven_starts_without_expanding_legacy(self):
        self.evidence.events = 64
        self.assertTrue(self.evidence.context(self.request())["virtualMediaPassed"])
        self.evidence.events = 84
        self.assertTrue(self.evidence.context(self.request("iframe"))["virtualMediaPassed"])
        with self.assertRaisesRegex(ValueError, "bound"):
            self.evidence.context(self.request("oopif"))
        legacy = RuntimeEvidence(RetainedEvidence(self.root), self.manifest["modes"])
        legacy.manifest = {"version": 1}; legacy.events = 64
        with self.assertRaisesRegex(ValueError, "bound"): legacy.context(self.request())

    def test_old_manifest_cannot_accept_a_new_media_context(self):
        self.evidence.manifest = {"version": 1}
        with self.assertRaisesRegex(ValueError, "explicitly selected"):
            self.evidence.context(self.request())
        self.assertFalse(list(self.root.glob("fingerprint-context-*.json")))

    def test_readonly_revalidation_never_rewrites_retained_data(self):
        from native_fingerprint_verify import ReadOnlyEvidence

        request = self.request()
        self.evidence.context(request)
        before = {path.name: (path.stat().st_mtime_ns, path.read_bytes()) for path in self.root.iterdir()}
        replay = RuntimeEvidence(ReadOnlyEvidence(self.root), self.manifest["modes"])
        replay.manifest, replay.rounds, replay.proofs = self.manifest, self.evidence.rounds, self.evidence.proofs
        self.assertTrue(replay.context(request)["virtualMediaPassed"])
        after = {path.name: (path.stat().st_mtime_ns, path.read_bytes()) for path in self.root.iterdir()}
        self.assertEqual(before, after)


if __name__ == "__main__":
    unittest.main()
