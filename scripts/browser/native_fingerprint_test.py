#!/usr/bin/env python3
"""Offline contracts only; these tests do not launch or validate a browser."""

from __future__ import annotations

import copy
import hashlib
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
import uuid

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(HERE / "gate"))
sys.path.insert(0, str(HERE / "windows-runtime/canary"))

from native_acceptance import expressions
from fingerprint.runtime.config import MAX_CONFIG_BYTES, read_private_json, validate_config, write_config
from fingerprint.runtime.evidence import RuntimeEvidence
from fingerprint.runtime.probes import combine, expression, sample_source
from fingerprint.runtime.test_proofs import NativeProofTests, MANIFEST, ROOT, attestation, oop_proof
from fingerprint.runtime.test_native_sources import NativeScriptTests
from fingerprint.runtime.validation import (BASELINE_REALMS, GLOBAL_TYPES, REALMS, bounded_json,
                                             compare_rounds, normalized_sample, validate_extended, validate_sample)

MODES = {"fonts": False, "speech": False, "media": False}


def device(seed):
    return {"hardwareConcurrency": 8, "deviceMemory": 8, "language": "en-US", "languages": ["en-US"],
            "timezone": "UTC", "webgl": {"supported": True, "pixels": hashlib.sha256(seed.encode()).hexdigest(),
                                          "vendor": "Generic", "renderer": "Generic", "params": {"MAX_TEXTURE_SIZE": 16384}},
            "webgl2": {"supported": False}, "webgpu": {"supported": False}}


def sample(context, seed="one"):
    document = context in {"main", "iframe", "oopif"}
    return {"realm": {"globalType": GLOBAL_TYPES[context], "document": document,
                      "embedded": context in {"iframe", "oopif"}, "secure": True,
                      "origin": "https://example.org" if context == "oopif" else "https://example.com"},
            "device": device(seed), "rendering": {"executed": False, "reason": "not_opted_in"},
            "screen": {"executed": False, "reason": "probe_not_available"}}


def extended(seed="one"):
    realms = {name: {"status": "executed", "value": sample(name, seed)} for name in BASELINE_REALMS}
    realms.update({name: {"status": "not_verified", "reason": "native_hook_missing"} for name in REALMS[4:]})
    active = {name: {"status": "not_verified", "reason": "native_hook_missing"}
              for name in ("localFonts", "remoteFont", "mediaCapture", "nativeScreenEvents")}
    return {"version": 1, "modes": MODES, "realms": realms, "active": active}


class LegacyEvidence:
    def __init__(self):
        self.files, self.probes = {}, []

    def save(self, name, value):
        if name in self.files:
            raise ValueError("Evidence cannot be overwritten")
        self.files[name] = copy.deepcopy(value)

    def probe(self, request):
        self.probes.append(request)
        return {"legacy_checks_invoked": True}

    def final(self):
        return {"legacy_final_invoked": True}


class ConfigTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.root = Path(self.temporary.name).resolve()
        self.root.chmod(0o700)
        (self.root / "bundle").mkdir(mode=0o700)
        for name in ("launcher", "canary"):
            (self.root / name).write_text("fixture")
        self.config = {"version": 1, "bundle": str(self.root / "bundle"), "launcher": str(self.root / "launcher"),
                       "output": str(self.root), "control": str(self.root / "control.sock"), "origin": "https://example.com",
                       "local_origin": "http://127.0.0.1:12345", "proxy_port": 12346,
                       "username": "a" * 32, "password": "b" * 64, "canary": str(self.root / "canary"),
                       "packet_capture_gate": False,
                       **expressions({"fixture": "offline_only"})}
        self.config["probe_expression"] = combine(self.config["probe_expression"], MODES)

    def tearDown(self):
        self.temporary.cleanup()

    def test_real_composed_source_stays_within_unchanged_config_bound(self):
        path, size = write_config(self.root, self.config)
        self.assertLess(size, MAX_CONFIG_BYTES)
        self.assertEqual(read_private_json(path), self.config)
        self.assertEqual(path.stat().st_mode & 0o777, 0o600)

    def test_oversize_or_unknown_config_is_refused(self):
        self.config["probe_expression"] = "x" * MAX_CONFIG_BYTES
        with self.assertRaisesRegex(ValueError, "65536"):
            validate_config(self.config, self.root)
        self.config["unexpected"] = True
        with self.assertRaises(ValueError):
            validate_config(self.config, self.root)

    def test_public_hardlinked_symlink_and_duplicate_json_inputs_are_refused(self):
        path = self.root / "private.json"
        path.write_text('{"x":1,"x":2}')
        path.chmod(0o600)
        with self.assertRaisesRegex(ValueError, "Duplicate"):
            read_private_json(path)
        path.write_text('{}')
        path.chmod(0o644)
        with self.assertRaises(ValueError):
            read_private_json(path)
        path.chmod(0o600)
        linked = self.root / "linked.json"
        os.link(path, linked)
        with self.assertRaises(ValueError):
            read_private_json(path)
        (self.root / "symlink.json").symlink_to(path)
        with self.assertRaises(OSError):
            read_private_json(self.root / "symlink.json")

    def test_external_origin_or_canary_escape_is_refused(self):
        self.config["origin"] = "https://claude.ai"
        with self.assertRaises(ValueError):
            validate_config(self.config, self.root)
        self.config["origin"] = "https://example.com"
        self.config["canary"] = str(self.root.parent / "canary")
        with self.assertRaises(ValueError):
            validate_config(self.config, self.root)


class ProbeTests(unittest.TestCase):
    def test_sample_is_a_standalone_function_with_explicit_safe_defaults(self):
        source = sample_source(MODES)
        self.assertTrue(source.startswith("async function sample(overrides = {})"))
        self.assertNotIn("__CM_", source)
        self.assertIn('"fonts":false,"speech":false,"media":false', source)
        self.assertIn("fakeMedia: options.media === true && options.fakeMediaAttested === true", source)
        self.assertRegex(source, r"options\.speech\s*===\s*true\s*&&\s*typeof speechSynthesis")
        self.assertRegex(source, r"options\.media\s*===\s*true\s*&&\s*typeof navigator\.mediaDevices")
        self.assertRegex(source, r"if\s*\(options\.fonts\s*===\s*true\)")

    def test_realms_have_bounded_lifecycles_and_explicit_missing_hooks(self):
        source = expression(MODES)
        self.assertIn("worker?.terminate()", source)
        self.assertIn("shared?.port.close()", source)
        self.assertIn("URL.revokeObjectURL", source)
        self.assertIn("27000", source)
        self.assertIn('realms.service = { status: "not_verified"', source)
        self.assertIn('realms.oopif = { status: "not_verified"', source)

    def test_modes_do_not_accept_truthy_numbers_or_unknown_options(self):
        with self.assertRaises(ValueError):
            sample_source({**MODES, "media": 1})
        with self.assertRaises(ValueError):
            sample_source({**MODES, "fakeMediaAttested": True})


class ValidationTests(unittest.TestCase):
    def test_loaded_worker_font_must_affect_actual_measurements(self):
        value = sample("service")
        value["rendering"] = {"executed": True,
            "textMetrics": [{"finite": True, "positiveWidth": True} for _ in range(6)],
            "fontPolicy": {"optionalMeasurementsHash": "a" * 64,
                           "webFont": {"executed": True, "loaded": True, "changedFromFallback": False}},
            "speech": {"supported": False, "speakExecuted": False},
            "media": {"supported": False, "captureExecuted": False}}
        with self.assertRaisesRegex(ValueError, "actual text measurements"):
            validate_sample(value, "service", {**MODES, "fonts": True})
        value["rendering"]["fontPolicy"]["webFont"]["changedFromFallback"] = True
        validate_sample(value, "service", {**MODES, "fonts": True})

    def test_inherited_blank_document_uses_effective_origin_without_accepting_opaque_origin(self):
        value = sample("iframe")
        value["realm"]["locationOrigin"] = "null"
        validate_sample(value, "iframe", MODES)
        value["realm"]["origin"] = "null"
        with self.assertRaisesRegex(ValueError, "realm"):
            validate_sample(value, "iframe", MODES)

    def test_baseline_keeps_actual_coverage_separate_from_missing_realms(self):
        normal, coverage = validate_extended(extended(), MODES)
        self.assertEqual(set(normal), set(BASELINE_REALMS))
        self.assertEqual(coverage["service"]["status"], "not_verified")
        self.assertEqual(coverage["main"]["api"]["webgl"], "executed")
        self.assertEqual(coverage["main"]["api"]["speech"], "not_opted_in")

    def test_page_values_cannot_be_presented_as_worker_execution(self):
        value = extended()
        value["realms"]["dedicated"]["value"] = sample("main")
        with self.assertRaisesRegex(ValueError, "realm"):
            validate_extended(value, MODES)

    def test_common_version_fields_need_not_differ_but_combined_identity_must(self):
        rounds = {}
        for number in range(3):
            normalized, _ = validate_extended(extended(str(number)), MODES)
            rounds[(str(number), 1)] = normalized
            rounds[(str(number), 2)] = copy.deepcopy(normalized)
        self.assertTrue(compare_rounds(rounds)["baseline_passed"])
        rounds[("2", 2)]["main"]["device"]["timezone"] = "Europe/Paris"
        self.assertFalse(compare_rounds(rounds)["baseline_passed"])

    def test_fewer_accounts_or_duplicate_fingerprints_cannot_pass(self):
        normalized, _ = validate_extended(extended(), MODES)
        with self.assertRaises(ValueError):
            compare_rounds({("one", 1): normalized, ("one", 2): normalized})
        rounds = {(str(number), phase): normalized for number in range(3) for phase in (1, 2)}
        self.assertFalse(compare_rounds(rounds)["baseline_passed"])

    def test_device_inconsistency_or_failed_realm_is_rejected(self):
        value = extended()
        value["realms"]["shared"]["value"]["device"]["hardwareConcurrency"] = 32
        with self.assertRaisesRegex(ValueError, "disagrees"):
            validate_extended(value, MODES)
        value = extended()
        value["realms"]["main"] = {"status": "failed", "error": "timeout"}
        with self.assertRaises(ValueError):
            validate_extended(value, MODES)

    def test_unattested_media_capture_is_always_rejected(self):
        value = sample("main")
        value["rendering"] = {"executed": True, "speech": {"supported": False, "speakExecuted": False},
                              "media": {"supported": True, "devices": [], "labelsValid": True,
                                        "groupsStableWithinDocument": True,
                                        "captureExecuted": True, "captures": []}}
        with self.assertRaisesRegex(ValueError, "attestation"):
            validate_sample(value, "main", {**MODES, "media": True})

    def test_document_group_salts_preserve_device_identity_and_group_membership(self):
        value = sample("main")
        value["rendering"] = {"media": {"devices": [
            {"id": "input-one", "group": "document-one", "kind": "audioinput", "label": "Microphone"},
            {"id": "output-one", "group": "document-one", "kind": "audiooutput", "label": "Speaker"}]}}
        other = copy.deepcopy(value)
        for device in other["rendering"]["media"]["devices"]:
            device["group"] = "new-document-salt"
        self.assertEqual(normalized_sample(value), normalized_sample(other))
        other["rendering"]["media"]["devices"][0]["group"] = "another-physical-group"
        self.assertNotEqual(normalized_sample(value), normalized_sample(other))
        other = copy.deepcopy(value)
        other["rendering"]["media"]["devices"][0]["id"] = "another-account-device"
        self.assertNotEqual(normalized_sample(value), normalized_sample(other))

    def test_only_execution_events_are_removed_from_identity(self):
        value = sample("main")
        value["screen"] = {"executed": True, "value": {"width": 1280, "window": {"screenX": 0}}}
        value["rendering"] = {"speech": {"speak": {"outcome": "ended", "events": ["start", "end"]}},
                              "media": {"captures": [{"live": True}]}}
        other = copy.deepcopy(value)
        other["rendering"]["speech"]["speak"]["events"].append("timing")
        self.assertEqual(normalized_sample(value), normalized_sample(other))
        other["screen"]["value"]["window"]["screenX"] = 10
        self.assertNotEqual(normalized_sample(value), normalized_sample(other))
        other["screen"]["value"]["window"]["screenX"] = 0
        other["device"]["timezone"] = "Asia/Taipei"
        self.assertNotEqual(normalized_sample(value), normalized_sample(other))

    def test_recursive_or_nonfinite_evidence_is_bounded(self):
        with self.assertRaises(ValueError):
            bounded_json({"x": float("nan")})
        value = {}
        for _ in range(20):
            value = {"x": value}
        with self.assertRaises(ValueError):
            bounded_json(value)

    def test_enumeration_order_does_not_change_normalized_identity(self):
        value = sample("main")
        voices = [{"language": "en-US", "uri": "voice-a", "name": "A"},
                  {"language": "ja-JP", "uri": "voice-b", "name": "B"}]
        devices = [{"kind": "audioinput", "id": "a", "group": "one"},
                   {"kind": "videoinput", "id": "b", "group": "two"}]
        value["rendering"] = {"speech": {"voices": voices, "hash": "first_order"},
                              "media": {"devices": devices, "hash": "first_order"}}
        other = copy.deepcopy(value)
        other["rendering"]["speech"]["voices"].reverse()
        other["rendering"]["media"]["devices"].reverse()
        other["rendering"]["speech"]["hash"] = "second_order"
        other["rendering"]["media"]["hash"] = "second_order"
        self.assertEqual(normalized_sample(value), normalized_sample(other))


class EvidenceTests(unittest.TestCase):
    def test_rejected_attestation_never_persists_native_command_line(self):
        legacy = LegacyEvidence()
        legacy.root = ROOT
        evidence = RuntimeEvidence(legacy, MODES)
        evidence.manifest = MANIFEST
        account = str(uuid.uuid4())
        evidence.probe({"account": account, "phase": 1, "probe": {"legacy": {}, "extended": extended()}})
        value = {**attestation(), "profile": str(ROOT / account / "browser"), "commandLine": "must not be saved"}
        with self.assertRaises(ValueError):
            evidence.context({"v": 1, "op": "fingerprint_context", "account": account, "phase": 1,
                              "context": "attestation", "value": value})
        self.assertNotIn(f"fingerprint-context-{account}-1-attestation.json", legacy.files)

    def test_all_realms_only_pass_after_valid_native_proofs_and_two_starts(self):
        legacy = LegacyEvidence()
        legacy.root = ROOT
        evidence = RuntimeEvidence(legacy, MODES)
        evidence.manifest = MANIFEST
        for number in range(3):
            account = str(uuid.uuid4())
            for phase in (1, 2):
                evidence.probe({"account": account, "phase": phase,
                                "probe": {"legacy": {}, "extended": extended(str(number))}})
                proof = {**attestation(), "profile": str(ROOT / account / "browser")}
                nonce = "1" * 32
                scope = "https://example.com/__cm_fingerprint/" + nonce + "/"
                service = {"version": 1, "nonce": nonce, "scope": scope, "script": scope + "worker.js",
                           "fulfilledRequests": 1, "activated": True, "unregistered": True,
                           "privateSampleSha256": "a" * 64, "scriptSha256": "f" * 64}
                values = [("attestation", proof), ("permissions", {"version": 1, "origin": "https://example.com",
                    "settings": {}, "queries": {}, "speechUserGesture": True, "userActivation": True, "documentVisible": True}),
                    ("serviceWorkerProof", service), ("oopProof", oop_proof()),
                    ("document", sample("main", str(number))), ("serviceWorker", sample("service", str(number))),
                    ("oopIframe", sample("oopif", str(number)))]
                for context, value in values:
                    evidence.context({"v": 1, "op": "fingerprint_context", "account": account, "phase": phase,
                                      "context": context, "value": value})
                if number == 0 and phase == 1:
                    captured = {"version": 1, "captureGateActive": True, "scope": "repeat_same_origin_main_only",
                        "newWorkerOrIframeCreated": False, "attestation": proof, "permissions": values[1][1], "fontProof": None}
                    for context, value in (("capturedProof", captured), ("capturedDocument", sample("main", str(number)))):
                        evidence.context({"v": 1, "op": "fingerprint_context", "account": account, "phase": phase,
                                          "context": context, "value": value})
        report = evidence.final()["fingerprint_extended"]
        self.assertTrue(report["all_realms_verified"])
        self.assertFalse(report["api_fingerprint_acceptance_passed"])
        self.assertFalse(report["full_fingerprint_acceptance_passed"])
        self.assertEqual(len(report["capture_scope"]["repeated_main_documents"]), 1)
        self.assertFalse(report["capture_scope"]["OS_service_attribution_verified"])
        from native_fingerprint_verify import extra_contexts
        with tempfile.TemporaryDirectory() as temporary:
            output = Path(temporary).resolve()
            for name, value in legacy.files.items():
                if not name.startswith("fingerprint-context-"):
                    continue
                value = copy.deepcopy(value)
                account = name[len("fingerprint-context-"):len("fingerprint-context-") + 36]
                if name.endswith("-attestation.json"):
                    value["profile"] = str(output / account / "browser")
                elif name.endswith("-capturedProof.json"):
                    value["attestation"]["profile"] = str(output / account / "browser")
                path = output / name
                path.write_text(json.dumps(value))
                path.chmod(0o600)
            before = set(output.iterdir())
            replay = extra_contexts(output, {**MANIFEST, "modes": MODES}, evidence.rounds, evidence.coverage)
            self.assertTrue(replay["all_realms_verified"])
            self.assertEqual(len(replay["capture_scope"]["repeated_main_documents"]), 1)
            self.assertEqual(before, set(output.iterdir()))

    def test_original_probe_stays_intact_and_raw_failures_are_preserved(self):
        legacy = LegacyEvidence()
        evidence = RuntimeEvidence(legacy, MODES)
        account = str(uuid.uuid4())
        request = {"v": 1, "op": "probe", "account": account, "phase": 1, "storage": {},
                   "probe": {"legacy": {"original": "unchanged"}, "extended": extended()}}
        evidence.probe(request)
        self.assertEqual(legacy.probes[0]["probe"], {"original": "unchanged"})
        self.assertIn(f"fingerprint-raw-{account}-1.json", legacy.files)
        bad = {**request, "phase": 2, "probe": {"legacy": {}, "extended": extended("changed")}}
        with self.assertRaisesRegex(ValueError, "changed"):
            evidence.probe(bad)
        self.assertIn(f"fingerprint-raw-{account}-2.json", legacy.files)

    def test_baseline_final_does_not_claim_complete_fingerprint_acceptance(self):
        legacy = LegacyEvidence()
        evidence = RuntimeEvidence(legacy, MODES)
        for number in range(3):
            account = str(uuid.uuid4())
            for phase in (1, 2):
                evidence.probe({"account": account, "phase": phase,
                                "probe": {"legacy": {}, "extended": extended(str(number))}})
        result = evidence.summary()
        self.assertTrue(result["baseline_passed"])
        self.assertFalse(result["all_realms_verified"])
        self.assertFalse(result["full_fingerprint_acceptance_passed"])
        self.assertTrue(result["missing_verification"])
        with self.assertRaisesRegex(ValueError, "hooks"):
            evidence.final()


if __name__ == "__main__":
    unittest.main()
