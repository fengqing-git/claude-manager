"""Native attribution and restart bookkeeping never substitute for raw pixel validation."""

import copy
from types import SimpleNamespace
import unittest

from . import transfer_observation as validation


class TransferObservationTests(unittest.TestCase):
    def native(self, role):
        main = role == "main"
        oop = role == "oopif"
        return {"context": role, "privateTransferSampleSha256": "a" * 64,
                "origin": "https://example.org" if oop else "https://example.com",
                "mainTargetId": "MAIN", "targetId": "OOP" if oop else "MAIN",
                "mainFrameId": "MAIN", "frameId": "MAIN" if main else "OOP" if oop else "CHILD",
                "parentFrameId": None if main else "MAIN", "executionContextId": 7,
                "targetType": "iframe" if oop else "page", "parentPolicy": "" if main else
                    "camera 'none'; microphone 'none'; geolocation 'none'" if oop else
                    "camera 'self'; microphone 'self'; geolocation 'none'"}

    def fixture(self):
        return {"canvas_transfers": True, "canvas_transfer_profile_version": 1,
                "canvas_transfer_source_sha256": "a" * 64}

    def test_native_main_and_same_origin_frames_are_distinct_and_linked(self):
        for role in ("main", "iframe"):
            value = self.native(role)
            self.assertEqual(validation.native_frame(value, role, self.fixture(), {}), "https://example.com")
            for key, invalid in (("mainFrameId", "OTHER"), ("privateTransferSampleSha256", "b" * 64),
                                 ("executionContextId", True), ("parentPolicy", "camera *")):
                with self.subTest(role=role, key=key), self.assertRaises(ValueError):
                    validation.native_frame({**value, key: invalid}, role, self.fixture(), {})

    def test_native_oop_must_match_separate_preceding_proof(self):
        value = self.native("oopif")
        proofs = {"oopProof": {"mainTargetId": "MAIN", "iframeTargetId": "OOP", "mainFrameId": "MAIN", "frameId": "OOP"}}
        self.assertEqual(validation.native_frame(value, "oopif", self.fixture(), proofs), "https://example.org")
        with self.assertRaises(ValueError): validation.native_frame(value, "oopif", self.fixture(), {})
        changed = copy.deepcopy(proofs)
        changed["oopProof"]["iframeTargetId"] = "ANOTHER"
        with self.assertRaises(ValueError): validation.native_frame(value, "oopif", self.fixture(), changed)

    def test_structure_refuses_nonfinite_and_oversized_raw_arrays(self):
        for value in ({"pixel": float("nan")}, {"pixel": list(range(16385))}, {"key": "x" * 4097}):
            with self.assertRaises(ValueError): validation.bounded(value)

    def evidence(self):
        rows = {(account, phase, context): {"ready": True, "coverage": {"raw": "executed"},
                   "identities": {"native.rgba": account * 64}}
                for account in ("a", "b", "c") for phase in (1, 2) for context in validation.CONTEXTS}
        return SimpleNamespace(manifest=self.fixture(), rounds={(a, p): {} for a in ("a", "b", "c")
                               for p in (1, 2)}, transfer_samples=rows)

    def test_selected_summary_requires_each_account_start_and_context(self):
        evidence = self.evidence()
        self.assertTrue(validation.summary(evidence)["passed"])
        evidence.transfer_samples.pop(("a", 2, "canvasTransferOop"))
        self.assertFalse(validation.summary(evidence)["passed"])

    def test_optional_third_start_cannot_drop_its_transfer_contexts(self):
        evidence = self.evidence()
        evidence.rounds[("a", 3)] = {}
        value = validation.summary(evidence)
        self.assertFalse(value["passed"])
        self.assertEqual(value["expected_contexts"], 21)
        self.assertEqual(len(value["missing"]), 3)

    def test_legacy_or_unready_evidence_cannot_pass_new_gate(self):
        evidence = self.evidence()
        evidence.manifest = {}
        self.assertFalse(validation.summary(evidence)["passed"])
        evidence = self.evidence()
        evidence.transfer_samples[("a", 1, "canvasTransferMain")]["ready"] = False
        self.assertFalse(validation.summary(evidence)["passed"])


if __name__ == "__main__":
    unittest.main()
