import copy
import unittest
import xml.etree.ElementTree as ET

from core_native import executed_cases


def summary():
    attributes = {"name": "AllTests", "tests": "1", "failures": "0", "errors": "0", "disabled": "0",
                  "time": "0.001", "timestamp": "2026-10-26T00:15:37"}
    root = ET.Element("testsuites", attributes)
    suite = ET.SubElement(root, "testsuite", {**attributes, "name": "Fixture"})
    ET.SubElement(suite, "testcase", name="Executed", classname="Fixture", status="run", time="0.001",
                  timestamp="2026-10-26T00:15:37")
    return root


class NativeXmlTests(unittest.TestCase):
    def test_exact_pinned_launcher_summary_accepts_the_omitted_result_field(self):
        self.assertEqual(executed_cases(summary()), (["Fixture.Executed"], True))

    def test_missing_time_unknown_summary_mixed_schema_and_bad_counts_are_refused(self):
        cases = []
        for node in (0, 1, 2):
            root = summary()
            list(root.iter())[node].attrib.pop("timestamp")
            cases.append(root)
        root = summary()
        root.attrib["name"] = "Unknown"
        cases.append(root)
        root = summary()
        root.attrib["tests"] = "2"
        cases.append(root)
        root = summary()
        root.attrib["tests"] = root[0].attrib["tests"] = "2"
        second = copy.deepcopy(root[0][0])
        second.attrib.update(name="Other", result="completed")
        root[0].append(second)
        cases.append(root)
        for root in cases:
            with self.subTest(xml=ET.tostring(root)), self.assertRaises(ValueError):
                executed_cases(root)

    def test_disabled_skipped_and_nested_failure_result_parts_are_refused(self):
        for tag in ("skipped", "failure", "error", "x-test-result-part"):
            root = summary()
            ET.SubElement(ET.SubElement(root[0][0], "nested"), tag)
            with self.subTest(tag=tag), self.assertRaises(ValueError):
                executed_cases(root)
        for field in ("disabled", "errors", "failures"):
            root = summary()
            root.attrib[field] = "1"
            with self.subTest(field=field), self.assertRaises(ValueError):
                executed_cases(root)


if __name__ == "__main__":
    unittest.main()
