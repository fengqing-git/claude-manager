"""Offline evidence contracts using the schemas observed on the Windows test PC."""

from copy import deepcopy
import hashlib
import json
from pathlib import Path
import tempfile
import unittest
from unittest import mock
import xml.etree.ElementTree as ElementTree

from net_capture_report import (ARTIFACTS, COMMANDS, DNS, Event, NETWORK, NS, OWNER,
                                PROCESS, TRACE, load_capture, matches_program,
                                read_events, summarize, timestamp, wfp_blocks)

PROGRAM = r"\browser\chrome.exe"
IMAGE = r"\Device\HarddiskVolume3\Claude Manager\browser\chrome.exe"
CONTROL = "cm-smoke-control-unique.invalid"


def iso(second):
    return f"2026-11-01T10:00:{second:02d}.0000000Z"


def moment(second):
    return timestamp(iso(second))


def lifetime(pid, born, ended, image=IMAGE, sequence="1"):
    data = {"ProcessID": str(pid), "CreateTime": iso(born), "ImageName": image,
            "ProcessSequenceNumber": sequence}
    return [Event(PROCESS, 1, 4, data, moment(born), 1),
            Event(PROCESS, 2, 4, dict(data, ExitTime=iso(ended)), moment(ended), 2)]


def network(pid=100, when=20, opcode=42):
    return Event(NETWORK, 58 if opcode == 42 else opcode, 4,
                 {"PID": str(pid), "daddr": "ff02::fb", "dport": "5353"}, moment(when), opcode)


def dns(pid=100, query="example.invalid", when=20, client=None, event_id=3006):
    data = {"QueryName": query}
    if client is not None:
        data["ClientPID"] = str(client)
    return Event(DNS, event_id, pid, data, moment(when), 0)


def capture():
    return {"schema": 1, "owner": OWNER, "state": "complete", "capture_completed": True,
            "trace_started": True, "trace_stopped": True, "enabled_providers": [NETWORK, DNS, PROCESS],
            "capture_started_utc": iso(0), "capture_ended_utc": iso(59),
            "trace": r"D:\capture\net.etl", "dns_control": {"pid": 200, "query_name": CONTROL}}


def clean_events():
    header = {"EventsLost": "0", "BuffersLost": "0", "SessionNameString": "cm-browser-net",
              "LogFileNameString": r"D:\capture\net.etl",
              "StartTime": str(moment(0) // 100 + 116444736000000000),
              "EndTime": str(moment(59) // 100 + 116444736000000000)}
    return ([Event(TRACE, 0, 4, header, moment(0), 0)] + lifetime(100, 10, 30) +
            lifetime(200, 2, 6, r"C:\Windows\System32\powershell.exe") +
            [dns(200, CONTROL, 3), dns(800, CONTROL, 4, client=200, event_id=3010), network(999, 8)])


def report(events=None, receipt=None, snapshots=({}, {})):
    return summarize(clean_events() if events is None else events, PROGRAM, ["cm-smoke"],
                     capture() if receipt is None else receipt, snapshots=snapshots)


class SummaryTests(unittest.TestCase):
    def test_complete_zero_observation_needs_a_dns_control_and_process_lifecycle(self):
        result = report()
        self.assertTrue(result["observation_valid"])
        self.assertTrue(result["network_passed"])
        self.assertTrue(result["dns_positive_control_verified"])
        self.assertEqual(result["direct_network_events"], 0)
        self.assertFalse(result["wire_transmission_verified"])

    def test_an_empty_or_missing_program_capture_cannot_pass(self):
        for events in ([], [network(999)]):
            result = report(events)
            self.assertFalse(result["observation_valid"])
            self.assertIsNone(result["network_passed"])
            self.assertIn("no_program_process_observed", result["limitations"])

    def test_old_traces_retain_negative_evidence_without_fabricating_a_pass(self):
        result = summarize(clean_events() + [network()], PROGRAM, [])
        self.assertEqual(result["direct_network_events"], 1)
        self.assertFalse(result["network_passed"])
        self.assertFalse(result["observation_valid"])
        self.assertIn("capture_completion_unverified", result["limitations"])

    def test_failed_or_missing_capture_receipts_cannot_pass(self):
        for receipt in ({}, dict(capture(), capture_completed=False)):
            result = report(receipt=receipt)
            self.assertFalse(result["observation_valid"])
            self.assertIsNone(result["network_passed"])

    def test_pid_reuse_does_not_attribute_another_programs_traffic_to_chrome(self):
        events = clean_events() + lifetime(100, 40, 50, r"C:\other.exe", "2") + [network(100, 45)]
        result = report(list(reversed(events)))
        self.assertTrue(result["observation_valid"])
        self.assertEqual(result["direct_network_events"], 0)
        self.assertEqual(result["program_processes"], 1)

    def test_two_browser_lifetimes_with_one_pid_are_separate_processes(self):
        result = report(clean_events() + lifetime(100, 40, 50, IMAGE, "2") + [network(100, 45)])
        self.assertEqual(result["program_processes"], 2)
        self.assertEqual(result["direct_network_events"], 1)
        self.assertFalse(result["network_passed"])

    def test_process_stop_basenames_do_not_discard_the_observed_executable_path(self):
        events = deepcopy(clean_events())
        for event in events:
            if event.provider == PROCESS and event.event_id == 2 and event.data["ProcessID"] == "100":
                event.data["ImageName"] = "chrome.exe"
        result = report(events + [network()])
        self.assertEqual(result["program_processes"], 1)
        self.assertEqual(result["direct_network_events"], 1)

    def test_overlapping_lifetimes_and_unexplained_pid_events_are_not_zero_proofs(self):
        for extra in (lifetime(100, 15, 40, r"C:\other.exe", "2") + [network()], [network(100, 35)]):
            result = report(clean_events() + extra)
            self.assertFalse(result["observation_valid"])
            self.assertIsNone(result["network_passed"])

    def test_a_process_still_live_or_missing_its_start_cannot_pass(self):
        for missing_id in (1, 2):
            events = [event for event in clean_events() if not
                       (event.provider == PROCESS and event.event_id == missing_id and event.data["ProcessID"] == "100")]
            result = report(events)
            self.assertIn("program_lifecycle_incomplete", result["limitations"])
            self.assertIsNone(result["network_passed"])
        result = report(snapshots=({"processes": [{"image": IMAGE}]}, {}))
        self.assertIn("program_present_at_capture_boundary", result["limitations"])

    def test_receives_and_connection_attempts_are_distinct_from_send_events(self):
        result = report(clean_events() + [network(opcode=43), network(opcode=12)])
        self.assertEqual((result["direct_network_events"], result["received_network_events"], result["connection_attempt_events"]), (0, 1, 1))
        result = report(clean_events() + [network()])
        self.assertEqual(result["direct_destinations"], {"[ff02::fb]:5353": 1})
        self.assertEqual(result["mdns_sent_events"], 1)

    def test_dns_client_pid_is_used_instead_of_the_dns_services_header_pid(self):
        result = report(clean_events() + [dns(800, "delegated.invalid", client=100, event_id=3010)])
        self.assertEqual(result["dns_service_query_events_by_program"], {"delegated.invalid": 1})
        self.assertFalse(result["network_passed"])
        result = report(clean_events() + [dns(100, "other.invalid", client=999, event_id=3010)])
        self.assertEqual(result["dns_queries_by_program"], {})
        self.assertTrue(result["network_passed"])

    def test_dns_caller_header_and_positive_control_both_matter(self):
        result = report(clean_events() + [dns(query="Direct.Example")])
        self.assertEqual(result["dns_query_calls_by_program"], {"direct.example": 1})
        for event_id in (3006, 3010):
            events = [event for event in clean_events() if not (event.provider == DNS and event.event_id == event_id)]
            result = report(events)
            self.assertFalse(result["dns_positive_control_verified"])
            self.assertIsNone(result["network_passed"])

    def test_unrecognized_or_undecoded_events_cannot_hide_a_program_query(self):
        for event in (dns(800, event_id=9999), network()._replace(opcode=99), network()._replace(decode_error=True)):
            result = report(clean_events() + [event])
            self.assertFalse(result["observation_valid"])
            self.assertIsNot(result["network_passed"], True)

    def test_event_and_buffer_loss_must_both_be_known_zero(self):
        for field, value in (("EventsLost", "1"), ("BuffersLost", "2"), ("EventsLost", None)):
            events = deepcopy(clean_events())
            if value is None:
                del events[0].data[field]
            else:
                events[0].data[field] = value
            result = report(events)
            self.assertIn("trace_loss_unknown_or_nonzero", result["limitations"])
            self.assertIsNone(result["network_passed"])

    def test_capture_interval_must_be_covered_by_the_same_trace(self):
        events = deepcopy(clean_events())
        events[0].data["LogFileNameString"] = r"D:\other\net.etl"
        result = report(events)
        self.assertIn("trace_output_identity_mismatch", result["limitations"])
        self.assertFalse(matches_program(r"C:\notbrowser\chrome.exe", PROGRAM))
        self.assertTrue(matches_program(IMAGE.replace(chr(92), chr(92) * 2), PROGRAM))


class ArtifactTests(unittest.TestCase):
    def stage(self, folder):
        for name in ARTIFACTS:
            (folder / name).write_text("nonempty", encoding="utf-8")
        commands = [{"log": name, "exit_code": 0} for name in sorted(COMMANDS)]
        (folder / "commands.jsonl").write_text("\n".join(json.dumps(item) for item in commands), encoding="utf-8-sig")
        receipt = capture()
        receipt["artifacts"] = {name: {"bytes": (folder / name).stat().st_size,
                              "sha256": hashlib.sha256((folder / name).read_bytes()).hexdigest()} for name in ARTIFACTS}
        (folder / "capture.json").write_text(json.dumps(receipt), encoding="utf-8-sig")
        return receipt

    def test_stale_receipts_do_not_cover_changed_or_empty_artifacts(self):
        with tempfile.TemporaryDirectory() as directory:
            folder = Path(directory)
            self.stage(folder)
            self.assertEqual(load_capture(folder)[1], [])
            (folder / "net.xml").write_text("changed", encoding="utf-8")
            self.assertIn("artifact_identity_mismatch:net.xml", load_capture(folder)[1])
            (folder / "net.xml").write_text("", encoding="utf-8")
            self.assertIn("artifact_missing_or_unsafe:net.xml", load_capture(folder)[1])

    def test_a_recorded_command_failure_invalidates_even_matching_artifacts(self):
        with tempfile.TemporaryDirectory() as directory:
            folder = Path(directory)
            receipt = self.stage(folder)
            commands = [{"log": name, "exit_code": 1 if name == "enable-dns.txt" else 0} for name in sorted(COMMANDS)]
            command_file = folder / "commands.jsonl"
            command_file.write_text("\n".join(json.dumps(item) for item in commands), encoding="utf-8")
            receipt["artifacts"]["commands.jsonl"] = {"bytes": command_file.stat().st_size,
                "sha256": hashlib.sha256(command_file.read_bytes()).hexdigest()}
            (folder / "capture.json").write_text(json.dumps(receipt), encoding="utf-8")
            self.assertIn("capture_command_missing_or_failed", load_capture(folder)[1])

    def test_the_reader_retains_timestamp_precision_and_rejects_broken_xml(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "net.xml"
            path.write_text(f'<Events><Event xmlns="{NS[1:-1]}"><System><Provider Name="{DNS}"/>'
                            '<EventID>3010</EventID><Opcode>0</Opcode><Execution ProcessID="800"/>'
                            '<TimeCreated SystemTime="2026-11-01T10:00:20.0000001Z"/></System><EventData>'
                            '<Data Name="ClientPID"> 100 </Data><Data Name="QueryName">test.invalid</Data>'
                            '</EventData></Event></Events>', encoding="utf-8")
            event = list(read_events(path))[0]
            self.assertEqual(event.timestamp - moment(20), 100)
            self.assertEqual(event.data["ClientPID"].strip(), "100")
            path.write_text('<Events><Event>', encoding="utf-8")
            with self.assertRaises(ElementTree.ParseError):
                list(read_events(path))

    def test_long_traces_continue_in_a_new_parser_between_events(self):
        event = (f'<Event xmlns="{NS[1:-1]}"><System><Provider Name="{DNS}"/><EventID>%d</EventID><Opcode>0</Opcode>'
                 '<Execution ProcessID="800"/></System></Event>\n')
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "net.xml"
            path.write_text("<Events>\n" + "".join(event % index for index in range(5)) + "</Events>\n", encoding="utf-8")
            with mock.patch("net_capture_report.READ_BYTES", 16):
                events = list(read_events(path, limit=1))
            self.assertEqual([item.event_id for item in events], list(range(5)))
            path.write_text("<Events>\n" + event % 1 + event % 2 + "<Event>", encoding="utf-8")
            with mock.patch("net_capture_report.READ_BYTES", 16), self.assertRaises(ElementTree.ParseError):
                list(read_events(path, limit=1))
            path.write_text("<Events>\n" + event % 1 + "<Bad></Wrong>" + event % 2 + "</Events>", encoding="utf-8")
            with self.assertRaises(ElementTree.ParseError):
                list(read_events(path, limit=1))

    def test_wfp_drops_are_counted_once_and_do_not_become_network_sends(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "wfp.xml"
            path.write_text(f'<netEvents><netEvent><item><header><appId>{IMAGE}</appId></header>'
                            '<classifyDrop><filterId>12</filterId></classifyDrop></item></netEvent>'
                            '<item><header><appId>C:\\other.exe</appId></header><classifyDrop/></item>'
                            '</netEvents>', encoding="utf-8")
            self.assertEqual(wfp_blocks(path, "chrome.exe"), 1)
            self.assertTrue(report()["network_passed"])


class CaptureScriptTests(unittest.TestCase):
    def test_capture_preserves_old_files_and_uses_checked_system_tools(self):
        source = Path(__file__).with_name("net_capture.ps1").read_text(encoding="utf-8")
        self.assertNotIn("Remove-Item", source)
        self.assertNotIn("New-Item -ItemType Directory -Force", source)
        self.assertIn("The named trace is already active; it was not changed.", source)
        self.assertIn("[Environment]::SystemDirectory", source)
        self.assertIn("$code -ne 0", source)
        self.assertIn("Confirm-OwnedTrace 'sessions-before-stop.txt'", source)
        self.assertIn("'-summary'", source)
        self.assertIn("'-report'", source)


if __name__ == "__main__":
    unittest.main()
