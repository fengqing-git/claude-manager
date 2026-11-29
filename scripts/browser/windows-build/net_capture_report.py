"""Report bounded ETW observations; missing evidence never becomes an isolation pass."""

from __future__ import annotations

import argparse
from collections import Counter, defaultdict, namedtuple
from datetime import datetime
import hashlib
import json
import ntpath
from pathlib import Path
import re
import xml.etree.ElementTree as ElementTree

NS = "{http://schemas.microsoft.com/win/2004/08/events/event}"
NETWORK = "Microsoft-Windows-Kernel-Network"
DNS = "Microsoft-Windows-DNS-Client"
PROCESS = "Microsoft-Windows-Kernel-Process"
TRACE = "{9e814aad-3204-11d2-9a82-006008a86939}"
SEGMENT_BYTES = 1024 ** 3
READ_BYTES = 1024 ** 2
EVENT_END = b"</Event>"
OWNER = "claude-manager-browser-net-capture-v1"
Event = namedtuple("Event", "provider event_id pid data timestamp opcode decode_error", defaults=(None, None, False))
ARTIFACTS = ("net.etl", "net.xml", "net-summary.txt", "net-report.xml", "wfp-events.xml",
             "processes-start.json", "processes-end.json", "commands.jsonl")
COMMANDS = {"sessions-before.txt", "start-network.txt", "enable-dns.txt", "enable-process.txt",
            "sessions-before-stop.txt", "stop-trace.txt", "tracerpt.txt", "wfp-export.txt"}


def number(text):
    text = str(text or "").strip()
    return int(text, 16) if text.lower().startswith("0x") else int(text or "0")


def timestamp(text):
    if not text:
        return None
    match = re.fullmatch(r"(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d)(?:\.(\d{1,9}))?(Z|[+-]\d\d:\d\d)", text.strip())
    if not match:
        raise ValueError("Invalid trace timestamp")
    second = datetime.fromisoformat(match[1] + match[3].replace("Z", "+00:00"))
    return int(second.timestamp()) * 10**9 + int((match[2] or "").ljust(9, "0"))


def filetime(text):
    return (number(text) - 116444736000000000) * 100 if text else None


def decode_event(element):
    system = element.find(NS + "System")
    provider = system.find(NS + "Provider") if system is not None else None
    if provider is None:
        raise ValueError("An event has no provider")
    execution, created = system.find(NS + "Execution"), system.find(NS + "TimeCreated")
    data = {}
    for item in element.iter(NS + "Data"):
        name = item.get("Name")
        if name:
            if name in data:
                raise ValueError("An event has duplicate data fields")
            data[name] = item.text
    return Event(provider.get("Name") or provider.get("Guid", "").lower(), number(system.findtext(NS + "EventID")),
                 number(execution.get("ProcessID")) if execution is not None else 0, data,
                 timestamp(created.get("SystemTime")) if created is not None else None,
                 number(system.findtext(NS + "Opcode")), element.find(NS + "ProcessingErrorData") is not None)


def parsed_events(parser, roots):
    for action, element in parser.read_events():
        if action == "start":
            roots.append(element)
        elif element.tag == NS + "Event":
            yield decode_event(element)
            element.clear()
            roots[0].clear()


def read_events(path, limit=SEGMENT_BYTES):
    """Stream decoded events, retaining 100 ns timestamps and provider payload PIDs.

    Expat stops with "out of memory" a little past 2 GiB, so long traces continue in a new
    parser between two events. A truncated file still fails when the last parser closes.
    """
    parser, roots, fed = ElementTree.XMLPullParser(events=("start", "end")), [], 0
    with open(path, "rb") as source:
        while block := source.read(READ_BYTES):
            cut = block.rfind(EVENT_END) if fed + len(block) >= limit else -1
            if cut >= 0:
                cut += len(EVENT_END)
                parser.feed(block[:cut] + b"</Events>")
                yield from parsed_events(parser, roots)
                parser.close()
                parser, roots, fed = ElementTree.XMLPullParser(events=("start", "end")), [], 0
                parser.feed(b"<Events>")
                block = block[cut:]
            parser.feed(block)
            fed += len(block)
            yield from parsed_events(parser, roots)
    parser.close()
    yield from parsed_events(parser, roots)


def matches_program(image, program):
    # tracerpt escapes separators in ImageName on the observed Windows build.
    image, program = ([part.lower() for part in value.replace("/", chr(92)).split(chr(92)) if part]
                      for value in (image or "", program))
    return bool(program and len(image) >= len(program) and image[-len(program):] == program)


def load_capture(folder):
    """Identify the artifacts copied from Windows, without trusting a stale success receipt."""
    errors = []
    path = folder / "capture.json"
    if not path.is_file() or path.is_symlink():
        return {}, ["capture_receipt_missing_or_unsafe"]
    capture = json.loads(path.read_text(encoding="utf-8-sig"))
    if (capture.get("owner") != OWNER or capture.get("schema") != 1 or
            capture.get("state") != "complete" or capture.get("capture_completed") is not True or
            capture.get("trace_started") is not True or capture.get("trace_stopped") is not True or
            capture.get("start_error") or capture.get("stop_error")):
        errors.append("capture_did_not_complete")
    if set(capture.get("enabled_providers", [])) != {NETWORK, DNS, PROCESS}:
        errors.append("required_providers_not_enabled")
    for name in ARTIFACTS:
        artifact = folder / name
        expected = capture.get("artifacts", {}).get(name, {})
        if not artifact.is_file() or artifact.is_symlink() or artifact.stat().st_size == 0:
            errors.append("artifact_missing_or_unsafe:" + name)
            continue
        with artifact.open("rb") as source:
            digest = hashlib.sha256()
            for chunk in iter(lambda: source.read(1024 * 1024), b""):
                digest.update(chunk)
        if artifact.stat().st_size != expected.get("bytes") or digest.hexdigest() != expected.get("sha256"):
            errors.append("artifact_identity_mismatch:" + name)
    if (folder / "commands.jsonl").is_file():
        commands = [json.loads(line) for line in (folder / "commands.jsonl").read_text(encoding="utf-8-sig").splitlines() if line]
        if (len(commands) != len(COMMANDS) or {item.get("log") for item in commands} != COMMANDS or
                any(item.get("exit_code") != 0 for item in commands)):
            errors.append("capture_command_missing_or_failed")
    return capture, errors


def summarize(events, program, names, capture=None, capture_errors=(), snapshots=()):
    capture = capture or {}
    errors = set(capture_errors)
    if not capture or capture.get("capture_completed") is not True:
        errors.add("capture_completion_unverified")
    beginning, ending = timestamp(capture.get("capture_started_utc")), timestamp(capture.get("capture_ended_utc"))
    if beginning is None or ending is None or ending <= beginning:
        errors.add("capture_interval_missing_or_invalid")
    totals, records, observations, headers = Counter(), {}, [], []
    for row in events:
        event = row if isinstance(row, Event) else Event(*row)
        totals[event.provider or "unknown"] += 1
        data = event.data
        if event.provider in {NETWORK, DNS, PROCESS} and (event.timestamp is None or event.decode_error):
            errors.add("required_event_missing_timestamp_or_payload")
        if event.provider == TRACE and event.event_id == 0 and event.opcode == 0 and "EventsLost" in data:
            headers.append(data)
        if event.provider == PROCESS and event.event_id in (1, 2):
            pid, born = number(data.get("ProcessID")), timestamp(data.get("CreateTime"))
            key = (pid, born, data.get("ProcessSequenceNumber"))
            life = records.setdefault(key, {"pid": pid, "born": born, "exit": None,
                                           "image": data.get("ImageName"), "started": False, "stopped": False})
            image = data.get("ImageName") or ""
            # ProcessStop carries only a basename on the observed Windows build.
            if not life["image"] or chr(92) in image or "/" in image:
                if life["image"] and not matches_program(image, life["image"]):
                    errors.add("process_image_identity_changed")
                life["image"] = image
            life["started" if event.event_id == 1 else "stopped"] = True
            if event.event_id == 2:
                life["exit"] = timestamp(data.get("ExitTime"))
        elif event.provider in (NETWORK, DNS):
            kept = {key: data[key] for key in ("PID", "ClientPID", "QueryName", "daddr", "dport") if key in data}
            observations.append(event._replace(data=kept))
    header = headers[0] if len(headers) == 1 else {}
    lost = {key: number(header[key]) if key in header else None for key in ("EventsLost", "BuffersLost")}
    if not header or any(value is None or value != 0 for value in lost.values()):
        errors.add("trace_loss_unknown_or_nonzero")
    if header.get("SessionNameString") != "cm-browser-net":
        errors.add("trace_session_unverified")
    trace_start, trace_end = filetime(header.get("StartTime")), filetime(header.get("EndTime"))
    if beginning is not None and ending is not None and (trace_start is None or trace_end is None or not trace_start <= beginning < ending <= trace_end):
        errors.add("capture_interval_not_covered_by_trace")
    if capture.get("trace") and ntpath.normcase(ntpath.normpath(header.get("LogFileNameString", ""))) != ntpath.normcase(ntpath.normpath(capture["trace"])):
        errors.add("trace_output_identity_mismatch")
    lives = defaultdict(list)
    for key, life in records.items():
        lives[life["pid"]].append((key, life))
    for snapshot in snapshots:
        for item in snapshot.get("processes", []):
            born = timestamp(item.get("created_utc"))
            for _, life in lives.get(number(item.get("pid")), []):
                if born is not None and life["born"] is not None and abs(born - life["born"]) < 1000 and item.get("image"):
                    if not life["image"] or matches_program(item["image"], life["image"]):
                        life["image"] = item["image"]
    program_lives = {key: life for key, life in records.items() if matches_program(life["image"], program)}
    program_pids = {life["pid"] for life in program_lives.values()}
    if not program_lives:
        errors.add("no_program_process_observed")
    complete_lifecycles = bool(program_lives)
    for life in program_lives.values():
        if (not life["started"] or not life["stopped"] or life["born"] is None or life["exit"] is None or
                life["exit"] < life["born"]):
            complete_lifecycles = False
            errors.add("program_lifecycle_incomplete")
        elif beginning is not None and ending is not None and not beginning <= life["born"] <= life["exit"] <= ending:
            errors.add("program_lifecycle_outside_capture_interval")
    for key, life in records.items():
        if key not in program_lives and life["image"] and chr(92) not in life["image"] and "/" not in life["image"] and matches_program(program, life["image"]):
            errors.add("matching_process_basename_has_no_full_path")
    for snapshot in snapshots:
        if any(matches_program(item.get("image"), program) for item in snapshot.get("processes", [])):
            errors.add("program_present_at_capture_boundary")
    if len(snapshots) != 2:
        errors.add("process_boundary_snapshots_missing")

    def identities(pid, when):
        return {key for key, life in lives.get(pid, []) if when is not None and life["born"] is not None and
                life["born"] <= when and (life["exit"] is None or when <= life["exit"])}

    sent, received, attempts, query_events, calls, service_queries, watched = (Counter() for _ in range(7))
    network_classes, unknown_dns, control_callers, control_clients = Counter(), 0, set(), set()
    control = capture.get("dns_control") or {}
    control_name = str(control.get("query_name", "")).lower().rstrip(".")
    control_pid = number(control.get("pid"))
    for event in observations:
        if event.timestamp is not None and beginning is not None and ending is not None and not beginning <= event.timestamp <= ending:
            continue
        data = event.data
        if event.provider == NETWORK:
            if not number(data.get("PID")):
                errors.add("network_payload_pid_missing")
                continue
            owners = identities(number(data["PID"]), event.timestamp)
            if not owners and number(data["PID"]) in program_pids:
                errors.add("network_pid_outside_observed_lifetime")
            if event.opcode not in (10, 11, 12, 13, 14, 15, 16, 17, 18, 42, 43, 49):
                errors.add("network_opcode_unrecognized")
            if not owners.intersection(program_lives):
                continue
            if len(owners) != 1:
                errors.add("ambiguous_program_pid_lifetime")
                continue
            addr, port = str(data.get("daddr", "unknown")).strip(), str(data.get("dport", "unknown")).strip()
            destination = ("[" + addr + "]" if ":" in addr else addr) + ":" + port
            network_classes[str(event.opcode)] += 1
            if event.opcode in (10, 14, 42):
                sent[destination] += 1
            elif event.opcode in (11, 43):
                received[destination] += 1
            elif event.opcode in (12, 15, 16):
                attempts[destination] += 1
        elif data.get("QueryName"):
            query = data["QueryName"].strip().lower().rstrip(".")
            if any(name.lower() in query for name in names):
                watched[query] += 1
            client = number(data.get("ClientPID"))
            if client:
                owner_pid = client
            elif event.event_id in (3006, 3008):
                owner_pid = event.pid
            else:
                unknown_dns += 1
                continue
            owners = identities(owner_pid, event.timestamp)
            if not owners and owner_pid in program_pids:
                errors.add("dns_client_pid_outside_observed_lifetime")
            if query == control_name and control_pid > 0 and owner_pid == control_pid:
                if event.event_id == 3006 and not client:
                    control_callers.update(owners)
                if client:
                    control_clients.update(owners)
            if owners.intersection(program_lives):
                if len(owners) != 1:
                    errors.add("ambiguous_program_pid_lifetime")
                    continue
                query_events[query] += 1
                if event.event_id == 3006 and not client:
                    calls[query] += 1
                if client:
                    service_queries[query] += 1
    control_valid = bool(control_name.endswith(".invalid") and control_callers.intersection(control_clients))
    if not control_valid:
        errors.add("dns_positive_control_unverified")
    if unknown_dns:
        errors.add("dns_query_schema_unrecognized")
    if not totals[NETWORK]:
        errors.add("no_network_provider_events_observed")
    valid = not errors
    return {"observation_valid": valid, "capture_completed": capture.get("capture_completed") is True,
            "network_passed": False if sent or query_events else True if valid else None,
            "limitations": sorted(errors), "program_processes": len(program_lives),
            "program_lifecycles_complete": complete_lifecycles,
            "program_pids": sorted(program_pids), "events": dict(totals),
            "trace_events_lost": lost["EventsLost"], "trace_buffers_lost": lost["BuffersLost"],
            "dns_positive_control_verified": control_valid, "dns_unrecognized_query_events": unknown_dns,
            "direct_network_events": sum(sent.values()), "direct_destinations": dict(sent.most_common(20)),
            "received_network_events": sum(received.values()), "connection_attempt_events": sum(attempts.values()),
            "program_network_events_by_opcode": dict(network_classes), "mdns_sent_events": sum(value for key, value in sent.items() if key.endswith(":5353")),
            "dns_queries_by_program": dict(query_events), "dns_query_calls_by_program": dict(calls),
            "dns_service_query_events_by_program": dict(service_queries),
            "dns_queries_for_watched_names_by_anyone": dict(watched),
            "wire_transmission_verified": False,
            "scope": "Kernel-Network send events describe the stack, not packets observed on the wire. WFP drops are separate attempts."}


def wfp_blocks(path, program):
    """Count matching classifyDrop netEvents once; the WFP snapshot has its own time range."""
    if not path.is_file():
        return None
    blocked = 0
    for _, element in ElementTree.iterparse(path, events=("end",)):
        if element.tag.rsplit("}", 1)[-1] in ("netEvent", "item"):
            tags = {item.tag.rsplit("}", 1)[-1].replace("_", "").lower() for item in element.iter()}
            apps = [item.text for item in element.iter() if item.tag.rsplit("}", 1)[-1].lower() == "appid"]
            if any(matches_program(app, program) for app in apps) and "classifydrop" in tags:
                blocked += 1
                element.clear()
    return blocked


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--program", default="\\browser\\chrome.exe")
    parser.add_argument("--watch", action="append", default=["cm-smoke"])
    args = parser.parse_args()
    try:
        capture, errors = load_capture(args.folder)
        snapshots = [json.loads((args.folder / name).read_text(encoding="utf-8-sig")) for name in
                     ("processes-start.json", "processes-end.json") if (args.folder / name).is_file()]
        report = summarize(read_events(args.folder / "net.xml"), args.program, args.watch, capture, errors, snapshots)
        report["wfp_blocked_attempts"] = wfp_blocks(args.folder / "wfp-events.xml", "chrome.exe")
        print(json.dumps(report, indent=1))
        return 0 if report["observation_valid"] else 2
    except (OSError, ValueError, ElementTree.ParseError, StopIteration, TypeError, AttributeError):
        print(json.dumps({"observation_valid": False, "network_passed": None,
                          "limitations": ["capture_artifact_invalid_or_unreadable"]}))
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
