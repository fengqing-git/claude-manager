#!/usr/bin/env python3
"""Read retained private observations without launching a browser or a fixture."""

from __future__ import annotations

import argparse
import json
from pathlib import Path
import re
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(HERE / "gate"))
sys.path.insert(0, str(HERE / "windows-runtime/canary"))

from native_acceptance_evidence import summarize
from fingerprint.runtime.config import private_directory, read_private_json
from fingerprint.runtime.evidence import CONTEXTS, OPTIONAL_CONTEXTS, PROOFS, RuntimeEvidence
from fingerprint.runtime.probes import validate_modes
from fingerprint.runtime.validation import compare_rounds, validate_extended
from fingerprint.runtime.media_assets import MEDIA_CONTEXTS, MEDIA_EVIDENCE_LIMIT, read_media_asset
from fingerprint.runtime.transfer_assets import CONTEXTS as TRANSFER_CONTEXTS, context_limit, read_asset as read_transfer_asset

RAW_NAME = re.compile(r"fingerprint-raw-([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})-([123])\.json\Z")
CONTEXT_NAME = re.compile(r"fingerprint-context-([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})-([123])-([A-Za-z]+)\.json\Z")


class ReadOnlyEvidence:
    def __init__(self, root):
        self.root = root

    def save(self, _name, _value):
        pass

    def save_media(self, _name, _value):
        pass

    def save_transfer(self, _name, _value):
        pass


def extra_contexts(output, manifest, rounds, coverage):
    replay = RuntimeEvidence(ReadOnlyEvidence(output), manifest["modes"])
    replay.manifest, replay.rounds, replay.coverage = manifest, rounds, coverage
    paths = sorted(output.glob("fingerprint-context-*.json"))
    if len(paths) > context_limit(manifest):
        raise ValueError("The bounded extended context count was exceeded")
    requests = []
    for path in paths:
        match = CONTEXT_NAME.fullmatch(path.name)
        if match is None or match[3] not in {*CONTEXTS, *OPTIONAL_CONTEXTS, *PROOFS, *MEDIA_CONTEXTS, *TRANSFER_CONTEXTS}:
            raise ValueError("A canonical dedicated extended context filename is required")
        requests.append({"v": 1, "op": "fingerprint_context", "account": match[1], "phase": int(match[2]),
                         "context": match[3], "value": read_private_json(path,
                             MEDIA_EVIDENCE_LIMIT if match[3] in MEDIA_CONTEXTS else 2 * 1024 * 1024)})
    order = {name: number for number, name in enumerate(("attestation", "permissions", "serviceWorkerProof",
        "oopProof", "fontProof", "document", "serviceWorker", "oopIframe", "capturedProof", "capturedDocument",
        *MEDIA_CONTEXTS, *TRANSFER_CONTEXTS))}
    for request in sorted(requests, key=lambda row: (row["account"], row["phase"], order[row["context"]])):
        replay.context(request)
    return replay.summary()


def verify(output):
    output = private_directory(output)
    marker = read_private_json(output / ".cm-native-acceptance.json")
    if marker != {"owner": "claude-manager/native-acceptance-v1"}:
        raise ValueError("The dedicated native acceptance owner marker is required")
    manifest = read_private_json(output / "fingerprint-manifest.json")
    read_media_asset(output, manifest)
    read_transfer_asset(output, manifest)
    modes = manifest.get("modes", {})
    validate_modes(modes)
    paths = sorted(output.glob("fingerprint-raw-*.json"))
    if len(paths) > 7:
        raise ValueError("The bounded native acceptance round count was exceeded")
    rounds, coverage, originals = {}, {}, {}
    for path in paths:
        match = RAW_NAME.fullmatch(path.name)
        if match is None:
            raise ValueError("A canonical account and phase are required in evidence names")
        key = (match[1], int(match[2]))
        envelope = read_private_json(path, 16 * 1024 * 1024)
        if not isinstance(envelope, dict) or set(envelope) != {"legacy", "extended"}:
            raise ValueError("Original acceptance evidence and extended observations are both required")
        originals[key] = summarize(envelope["legacy"])
        if originals[key]["main"]["audio_sha256"] is None:
            raise ValueError("The retained real audio observation is missing")
        rounds[key], coverage[key] = validate_extended(envelope["extended"], modes)
    result = compare_rounds(rounds)
    accounts = sorted({account for account, _ in rounds})
    legacy_stable = all(originals[(account, 1)] == originals[(account, 2)] for account in accounts)
    legacy_unique = all(len({originals[(account, 1)][realm]["canvas_sha256"] for account in accounts}) == 3
                        for realm in ("main", "frame", "worker", "shared"))
    legacy_unique &= len({originals[(account, 1)]["main"]["audio_sha256"] for account in accounts}) == 3
    result.update(extra_contexts(output, manifest, rounds, coverage))
    native = read_private_json(output / "acceptance-result.json", 4 * 1024 * 1024)
    result.update({"native_acceptance_execution_completed": native.get("passed") is True,
                   "legacy_canvas_audio_stable": legacy_stable, "legacy_canvas_audio_unique": legacy_unique,
                   "full_fingerprint_acceptance_passed": False,
                   "scope": "retained_real_API_values_and_strict_native_proofs; native_input_and_OS_service_network_are_separate"})
    result["baseline_passed"] &= result["native_acceptance_execution_completed"] and legacy_stable and legacy_unique
    result["api_fingerprint_acceptance_passed"] &= result["baseline_passed"]
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    gate = parser.add_mutually_exclusive_group()
    gate.add_argument("--require-complete", action="store_true")
    gate.add_argument("--require-api", action="store_true", help="Require all six realms and explicitly selected active API tests")
    gate.add_argument("--require-virtual-media", action="store_true", help="Require the separate new fixed virtual capture acceptance")
    arguments = parser.parse_args()
    try:
        report = verify(arguments.output)
    except (OSError, ValueError, KeyError, TypeError) as error:
        report = {"baseline_passed": False, "full_fingerprint_acceptance_passed": False,
                  "error": type(error).__name__, "reason": str(error)[:200]}
    print(json.dumps(report, indent=2, allow_nan=False))
    passed = report.get("virtual_media_acceptance_passed", False) if arguments.require_virtual_media else (
        report["full_fingerprint_acceptance_passed"] if arguments.require_complete else (
        report.get("api_fingerprint_acceptance_passed", False) if arguments.require_api else report["baseline_passed"])
    )
    return 0 if passed else 1


if __name__ == "__main__":
    raise SystemExit(main())
