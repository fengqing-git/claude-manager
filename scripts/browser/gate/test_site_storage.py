import unittest

from site_storage import storage_expression, validate_storage


class SiteStorageTests(unittest.TestCase):
    account = "0123456789abcdef" * 2

    def result(self, phase):
        expected = None if phase == 1 else self.account
        return {"before": {"indexeddb": expected, "cache_storage": expected},
                "after": {"indexeddb": self.account, "cache_storage": self.account}, "written": True}

    def test_both_storage_types_must_start_empty_and_persist_after_restart(self):
        for phase in (1, 2):
            validate_storage(self.result(phase), self.account, phase)

    def test_foreign_or_lost_value_in_either_storage_type_is_rejected(self):
        for phase in (1, 2):
            for field in ("indexeddb", "cache_storage"):
                result = self.result(phase)
                result["before"][field] = "f" * 32 if phase == 1 else None
                with self.assertRaises(ValueError):
                    validate_storage(result, self.account, phase)

    def test_partial_write_or_incomplete_observation_is_not_a_pass(self):
        for field in ("indexeddb", "cache_storage"):
            result = self.result(1)
            result["after"][field] = None
            with self.assertRaises(ValueError):
                validate_storage(result, self.account, 1)
        for result in ({}, {**self.result(1), "written": False}, {**self.result(1), "unknown": True}):
            with self.assertRaises(ValueError):
                validate_storage(result, self.account, 1)

    def test_script_rejects_ambiguous_identity_or_phase(self):
        for account, phase in (("x'bad", 1), (self.account, True), (self.account, 3)):
            with self.assertRaises(ValueError):
                storage_expression(account, phase)


if __name__ == "__main__":
    unittest.main()
