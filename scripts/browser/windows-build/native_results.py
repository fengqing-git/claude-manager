"""Require executed gtest cases and the Windows-specific private-pipe coverage."""

from __future__ import annotations

from datetime import datetime
import re
import xml.etree.ElementTree as ElementTree

DEBUG_TESTS = {
    "CmBrowserDebugPipe.AcceptsDistinctPipesAndRemovesInheritance",
    "CmBrowserDebugPipe.RejectsZeroNoncanonicalOverflowAndNonPipeHandles",
    "CmBrowserDebugPipe.RejectsRepeatedControlNetworkAndDuplicatedObjects",
}


def launcher_summary(root):
    summary = {"name", "tests", "failures", "disabled", "errors", "time", "timestamp"}
    fields = {"name", "status", "time", "timestamp", "classname"}

    def check_summary(node):
        if (set(node.attrib) != summary or not node.attrib["name"]
                or any(node.attrib[name] != "0" for name in ("failures", "disabled", "errors"))
                or not re.fullmatch(r"[1-9][0-9]*", node.attrib["tests"])):
            raise ValueError("Unknown or unsuccessful Chromium launcher summary")
        check_time(node)

    def check_time(node):
        if not re.fullmatch(r"[0-9]+\.[0-9]{3}", node.attrib.get("time", "")):
            raise ValueError("Invalid Chromium launcher duration")
        datetime.strptime(node.attrib.get("timestamp", ""), "%Y-%m-%dT%H:%M:%S")

    check_summary(root)
    if root.attrib["name"] != "AllTests" or not list(root):
        raise ValueError("Expected the known Chromium launcher AllTests summary")
    count = 0
    for suite in root:
        if suite.tag != "testsuite":
            raise ValueError("Unexpected Chromium launcher summary child")
        check_summary(suite)
        if len(suite) != int(suite.attrib["tests"]):
            raise ValueError("Chromium launcher suite count differs")
        for case in suite:
            if (case.tag != "testcase" or set(case.attrib) != fields or list(case)
                    or not case.attrib["name"] or case.attrib["status"] != "run"
                    or case.attrib["classname"] != suite.attrib["name"]):
                raise ValueError("An expected Chromium launcher case did not succeed")
            check_time(case)
            count += 1
    if count != int(root.attrib["tests"]):
        raise ValueError("Chromium launcher root and suite counts differ")


def validate(path, target):
    outcome = ElementTree.parse(path).getroot()
    count = int(outcome.attrib.get("tests", "0"))
    if (outcome.tag != "testsuites" or count <= 0
            or int(outcome.attrib.get("failures", "-1")) != 0
            or int(outcome.attrib.get("errors", "-1")) != 0
            or int(outcome.attrib.get("disabled", "0")) != 0
            or int(outcome.attrib.get("skipped", "0")) != 0):
        raise ValueError("Native gtest XML contains failures, errors or no tests")
    cases = list(outcome.iter("testcase"))
    chromium = any("result" not in case.attrib for case in cases)
    if chromium:
        launcher_summary(outcome)
    names = []
    for case in cases:
        if (case.attrib.get("status") != "run" or (not chromium and case.attrib.get("result") != "completed")
                or any(child.tag in {"skipped", "failure", "error", "x-test-result-part"} for child in case.iter())):
            raise ValueError("An expected native gtest case did not complete successfully")
        names.append(case.attrib.get("classname", "") + "." + case.attrib.get("name", ""))
    if len(names) != count or len(set(names)) != count:
        raise ValueError("Native gtest case count differs or repeats")
    if target == "cm_browser_bootstrap_unittests" and not DEBUG_TESTS.issubset(names):
        raise ValueError("All three real Windows private-pipe tests are required")
    return {"file": str(path), "tests": count, "status": "passed", "cases": names}
