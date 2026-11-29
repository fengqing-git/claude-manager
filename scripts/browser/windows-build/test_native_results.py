"""Reject false positive native-test receipts."""

from pathlib import Path
import tempfile
import unittest
import xml.etree.ElementTree as ElementTree

from native_results import DEBUG_TESTS, validate


class NativeResultsTests(unittest.TestCase):
    def check(self, cases, count=None, **attributes):
        attributes = {"tests": str(len(cases) if count is None else count),
                      "failures": "0", "errors": "0", **attributes}
        summary = " ".join(f'{key}="{value}"' for key, value in attributes.items())
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "results.xml"
            path.write_text(f'<testsuites {summary}><testsuite>{"".join(cases)}</testsuite></testsuites>')
            return validate(path, "cm_browser_bootstrap_unittests")

    def cases(self):
        return [f'<testcase classname="{name.split(".")[0]}" name="{name.split(".")[1]}" status="run" result="completed"/>'
                for name in sorted(DEBUG_TESTS)]

    def test_accepts_all_windows_specific_executed_cases(self):
        self.assertEqual(self.check(self.cases())["tests"], 3)

    def test_rejects_missing_windows_branch(self):
        with self.assertRaises(ValueError):
            self.check(self.cases()[:2])

    def test_rejects_skipped_and_not_run_cases(self):
        for case in ('<testcase status="notrun" result="suppressed"/>',
                     '<testcase status="run" result="completed"><skipped/></testcase>',
                     '<testcase status="run" result="completed"><x-test-result-part type="skip"/></testcase>'):
            with self.subTest(case=case), self.assertRaises(ValueError):
                self.check(self.cases() + [case])

    def test_rejects_disagreement_and_duplicate_cases(self):
        with self.assertRaises(ValueError):
            self.check(self.cases(), count=4)
        with self.assertRaises(ValueError):
            self.check(self.cases() + self.cases()[:1])

    def test_rejects_empty_or_failed_summary(self):
        for cases, attributes in (([], {}), (self.cases(), {"failures": "1"}),
                                  (self.cases(), {"errors": "1"}), (self.cases(), {"disabled": "1"}),
                                  (self.cases(), {"skipped": "1"})):
            with self.subTest(attributes=attributes), self.assertRaises(ValueError):
                self.check(cases, **attributes)

    def launcher(self, change=None):
        attributes = {"name": "AllTests", "tests": "3", "failures": "0", "disabled": "0", "errors": "0",
                      "time": "0.005", "timestamp": "2026-10-26T00:17:09"}
        root = ElementTree.Element("testsuites", attributes)
        suite = ElementTree.SubElement(root, "testsuite", {**attributes, "name": "CmBrowserDebugPipe"})
        for name in sorted(DEBUG_TESTS):
            ElementTree.SubElement(suite, "testcase", {"name": name.split(".")[1], "classname": "CmBrowserDebugPipe",
                "status": "run", "time": "0.000", "timestamp": attributes["timestamp"]})
        if change:
            change(root, suite, suite[0])
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "launcher.xml"
            ElementTree.ElementTree(root).write(path, encoding="utf-8", xml_declaration=True)
            return validate(path, "cm_browser_bootstrap_unittests")

    def test_accepts_only_the_pinned_chromium_launcher_summary_without_result(self):
        self.assertEqual(self.launcher()["tests"], 3)

    def test_rejects_unknown_incomplete_disabled_or_failed_launcher_schema(self):
        changes = [lambda r,s,c:r.set("name", "Unknown"), lambda r,s,c:r.set("disabled", "1"),
                   lambda r,s,c:s.set("tests", "2"), lambda r,s,c:s.set("failures", "1"),
                   lambda r,s,c:c.set("result", "completed"), lambda r,s,c:c.attrib.pop("timestamp"),
                   lambda r,s,c:c.set("time", "NaN"), lambda r,s,c:c.set("status", "notrun"),
                   lambda r,s,c:ElementTree.SubElement(c, "failure"), lambda r,s,c:r.set("extra", "unknown")]
        for index, change in enumerate(changes):
            with self.subTest(change=index), self.assertRaises(ValueError):
                self.launcher(change)


if __name__ == "__main__":
    unittest.main()
