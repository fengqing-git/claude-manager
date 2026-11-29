"""Reject missing execution and identity leaks even when aggregate hashes differ."""

import copy
import hashlib
import unittest

from .readback_evidence import compare_domains, observation


def rows():
    result = {}
    for account in ("a", "b", "c"):
        identities = {domain: hashlib.sha256((account + domain).encode()).hexdigest()
                      for domain in ("canvas.offscreen", "audio.time", "gpu.color")}
        for phase in (1, 2):
            for context in ("window", "worker"):
                result[(account, phase, context)] = {"ready": True, "identities": dict(identities)}
    return result


class ReadbackEvidenceTests(unittest.TestCase):
    def test_each_domain_is_distinct_stable_and_consistent_across_contexts(self):
        result = compare_domains(rows(), ["a", "b", "c"], ["window", "worker"])
        self.assertTrue(result["passed"])
        self.assertEqual(result["required_observations"], 12)

    def test_a_unique_canvas_cannot_mask_a_shared_audio_identity(self):
        values = rows()
        for row in values.values():
            row["identities"]["audio.time"] = "a" * 64
        result = compare_domains(values, ["a", "b", "c"], ["window", "worker"])
        self.assertFalse(result["passed"])
        self.assertFalse(result["unique_domains"]["window.audio.time"])

    def test_missing_worker_restart_cannot_pass(self):
        values = rows()
        del values[("c", 2, "worker")]
        result = compare_domains(values, ["a", "b", "c"], ["window", "worker"])
        self.assertFalse(result["passed"])
        self.assertEqual(result["missing"], [["c", 2, "worker"]])

    def test_failed_execution_cannot_be_replaced_by_distinct_hashes(self):
        values = rows()
        values[("a", 1, "window")]["ready"] = False
        self.assertFalse(compare_domains(values, ["a", "b", "c"], ["window", "worker"])["passed"])

    def test_restart_and_cross_context_changes_fail_independently(self):
        values = rows()
        values[("a", 2, "worker")]["identities"]["gpu.color"] = "e" * 64
        result = compare_domains(values, ["a", "b", "c"], ["window", "worker"])
        self.assertFalse(result["passed"])
        values = rows()
        for phase in (1, 2):
            values[("a", phase, "worker")]["identities"]["gpu.color"] = "e" * 64
        result = compare_domains(values, ["a", "b", "c"], ["window", "worker"])
        self.assertTrue(all(result["stable_domains"].values()))
        self.assertFalse(result["consistent_realms"]["a"])

    def test_a_later_proxy_recovery_start_must_also_preserve_identity(self):
        values = rows()
        values[("a", 3, "window")] = copy.deepcopy(values[("a", 1, "window")])
        values[("a", 3, "window")]["identities"]["canvas.offscreen"] = "e" * 64
        self.assertFalse(compare_domains(values, ["a", "b", "c"], ["window", "worker"])["passed"])

    def test_disappearing_exposed_domains_and_legacy_missing_coverage_fail(self):
        values = rows()
        del values[("c", 1, "worker")]["identities"]["gpu.color"]
        self.assertFalse(compare_domains(values, ["a", "b", "c"], ["window", "worker"])["passed"])
        self.assertFalse(observation({}, {})["ready"])


if __name__ == "__main__":
    unittest.main()
