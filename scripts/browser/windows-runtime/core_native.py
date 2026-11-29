"""Recognize the pinned Chromium launcher summary without accepting skipped cases."""

from datetime import datetime
import re

WRITER = "base/test/launcher/test_results_tracker.cc"
WRITER_SHA256 = "b24ed7f28b453b7688af41b1d58c37a86f5a67e667fd2ac6601603f7751d4b00"
PARSER_SHA256 = "b66a8a9dd60994ef9d55810220113a08347a48a810d8da9ac4fe5c1b13ad2895"


def launcher_summary(root):
    summary = {"name", "tests", "failures", "disabled", "errors", "time", "timestamp"}
    fields = {"name", "status", "time", "timestamp", "classname"}

    def check_time(node):
        if not re.fullmatch(r"[0-9]+\.[0-9]{3}", node.attrib.get("time", "")):
            raise ValueError("Invalid pinned launcher duration")
        datetime.strptime(node.attrib.get("timestamp", ""), "%Y-%m-%dT%H:%M:%S")

    def summary_node(node):
        if (set(node.attrib) != summary or not node.attrib["name"] or
                any(node.attrib[name] != "0" for name in ("failures", "disabled", "errors")) or
                not re.fullmatch(r"[1-9][0-9]*", node.attrib["tests"])):
            raise ValueError("Unknown or unsuccessful pinned launcher summary")
        check_time(node)

    summary_node(root)
    if root.attrib["name"] != "AllTests" or not list(root):
        raise ValueError("Known Chromium AllTests summary required")
    count = 0
    for suite in root:
        if suite.tag != "testsuite":
            raise ValueError("Unexpected Chromium launcher summary child")
        summary_node(suite)
        if len(suite) != int(suite.attrib["tests"]):
            raise ValueError("Pinned launcher suite count differs")
        for case in suite:
            if (case.tag != "testcase" or set(case.attrib) != fields or list(case) or
                    not case.attrib["name"] or case.attrib["status"] != "run" or
                    case.attrib["classname"] != suite.attrib["name"]):
                raise ValueError("Pinned launcher case did not succeed")
            check_time(case)
            count += 1
    if count != int(root.attrib["tests"]):
        raise ValueError("Pinned launcher root and suite counts differ")


def executed_cases(root):
    if (root.tag != "testsuites" or int(root.attrib.get("tests", "0")) <= 0 or
            any(int(root.attrib.get(name, "-1")) != 0 for name in ("failures", "errors")) or
            any(int(root.attrib.get(name, "0")) != 0 for name in ("disabled", "skipped"))):
        raise ValueError("Native XML contains unsuccessful or zero tests")
    cases = list(root.iter("testcase"))
    chromium = any("result" not in case.attrib for case in cases)
    if chromium:
        launcher_summary(root)
    names = []
    for case in cases:
        if (case.attrib.get("status") != "run" or
                (not chromium and case.attrib.get("result") != "completed") or
                any(child.tag in {"skipped", "failure", "error", "x-test-result-part"} for child in case.iter())):
            raise ValueError("Native XML case did not complete successfully")
        names.append(case.attrib.get("classname", "") + "." + case.attrib.get("name", ""))
    if len(names) != int(root.attrib["tests"]) or len(set(names)) != len(names):
        raise ValueError("Native XML has missing or repeated cases")
    return names, chromium
