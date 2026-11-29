"""Each account identity domain must be stable and distinct; common capabilities need not differ."""

import copy
import types
import unittest

from .media_assets import MEDIA_CONTEXTS
from .media_summary import summary
from .media_validation import digest


def evidence():
    result = types.SimpleNamespace(manifest={"virtual_media": True, "media_profile_version": 1,
        "modes": {"media": True}}, rounds={}, media_samples={})
    for account in ("one", "two", "three"):
        for phase in (1, 2):
            result.rounds[(account, phase)] = {}
            for context in MEDIA_CONTEXTS:
                site = "org" if context == "virtualMediaOop" else "com"
                result.media_samples[(account, phase, context)] = {"ready": True, "coverage": {"capture": "executed"},
                    "gaps": [], "canonical": {"video": [640, 480, 30], "audio": [48000, 1, 480]},
                    "identities": {kind + suffix: digest(account + site + kind + suffix)
                        for kind in ("audioinput", "videoinput", "audiooutput") for suffix in (".id", ".alias")}}
    return result


class MediaSummaryTests(unittest.TestCase):
    def test_each_of_18_documents_is_independently_required(self):
        value = evidence(); result = summary(value)
        self.assertTrue(result["passed"])
        self.assertEqual(result["expected_media_contexts"], 18)
        self.assertEqual(len(result["unique_identity_domains"]), 18)
        del value.media_samples[("three", 2, "virtualMediaOop")]
        self.assertFalse(summary(value)["passed"])

    def test_one_shared_alias_cannot_be_masked_by_distinct_ids(self):
        value = evidence()
        for row in value.media_samples.values(): row["identities"]["audioinput.alias"] = "a" * 64
        self.assertFalse(summary(value)["passed"])

    def test_restart_drift_and_same_origin_path_disagreement_fail(self):
        for failure in ("restart", "iframe"):
            value = evidence()
            phases = (2,) if failure == "restart" else (1, 2)
            for phase in phases: value.media_samples[("one", phase, "virtualMediaIframe")]["identities"]["videoinput.id"] = "a" * 64
            with self.subTest(failure=failure): self.assertFalse(summary(value)["passed"])

    def test_origin_partition_and_common_capability_consistency_are_enforced(self):
        value = evidence()
        for phase in (1, 2):
            value.media_samples[("one", phase, "virtualMediaOop")]["identities"] = copy.deepcopy(
                value.media_samples[("one", phase, "virtualMediaMain")]["identities"])
        self.assertFalse(summary(value)["passed"])
        value = evidence(); value.media_samples[("two", 1, "virtualMediaMain")]["canonical"]["audio"] = [44100, 2]
        self.assertFalse(summary(value)["passed"])

    def test_unavailable_api_is_never_promoted_to_a_pass_or_keyerror(self):
        value = evidence(); row = value.media_samples[("one", 1, "virtualMediaMain")]
        row.update(ready=False, identities={}, gaps=["audio_frames:not_exposed"])
        self.assertFalse(summary(value)["passed"])

    def test_recovery_start_adds_three_contexts_and_must_stay_stable(self):
        value = evidence(); value.rounds[("one", 3)] = {}
        self.assertFalse(summary(value)["passed"])
        for context in MEDIA_CONTEXTS:
            value.media_samples[("one", 3, context)] = copy.deepcopy(value.media_samples[("one", 1, context)])
        self.assertTrue(summary(value)["passed"])
        self.assertEqual(summary(value)["expected_media_contexts"], 21)
        value.media_samples[("one", 3, "virtualMediaMain")]["identities"]["audioinput.id"] = "a" * 64
        self.assertFalse(summary(value)["passed"])

    def test_old_manifest_cannot_claim_virtual_media_even_if_other_hashes_are_unique(self):
        value = evidence(); value.manifest = {"version": 1}
        self.assertFalse(summary(value)["passed"])
        self.assertEqual(summary(value)["status"], "not_requested")


if __name__ == "__main__":
    unittest.main()
