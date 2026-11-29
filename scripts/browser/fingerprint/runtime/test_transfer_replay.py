"""Retained Canvas evidence must replay without rewriting files or widening limits."""

import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

HERE = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(HERE / "gate"))
sys.path.insert(0, str(HERE / "windows-runtime/canary"))

from ..canvas_transfer.test_validate import fixture
from .evidence import RuntimeEvidence
from .transfer_assets import write_asset
import native_fingerprint_verify as verification

ACCOUNT = "00000000-0000-0000-0000-000000000001"
MODES = {"fonts": False, "speech": False, "media": False}


class RetainedEvidence:
    def __init__(self, root):
        self.root = root

    def save(self, name, value):
        if not name.startswith("fingerprint-transfer-validation-"):
            raise AssertionError("Canvas raw evidence requires its bounded private writer")
        path = self.root / name
        with path.open("x") as output:
            json.dump(value, output)
        path.chmod(0o600)


class RecordingEvidence:
    def __init__(self, *_args):
        self.contexts = []

    def context(self, request):
        self.contexts.append(request["context"])

    def summary(self):
        return self.contexts


class CanvasReplayTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name).resolve()
        self.root.chmod(0o700)
        self.manifest = {**write_asset(self.root, True), "modes": MODES}

    def snapshot(self):
        return {p.name: (p.stat().st_ino, p.stat().st_mtime_ns, p.stat().st_mode, p.read_bytes())
                for p in self.root.iterdir()}

    def test_actual_raw_validation_replays_without_replacing_retained_files(self):
        native = {"context": "main", "privateTransferSampleSha256": self.manifest["canvas_transfer_source_sha256"],
                  "origin": "https://example.com", "mainTargetId": "MAIN", "targetId": "MAIN",
                  "mainFrameId": "MAIN", "frameId": "MAIN", "parentFrameId": None,
                  "executionContextId": 7, "targetType": "page", "parentPolicy": ""}
        value = {"version": 1, "native": native, "sample": {"kind": "cm-canvas-transfer-observation-v1",
                 "realm": {"globalType": "Window", "document": True, "origin": "https://example.com",
                           "locationOrigin": "https://example.com", "secure": True, "embedded": False,
                           "visible": True}, "value": fixture()}}
        request = {"v": 1, "op": "fingerprint_context", "account": ACCOUNT, "phase": 1,
                   "context": "canvasTransferMain", "value": value}
        recorder = RuntimeEvidence(RetainedEvidence(self.root), MODES)
        recorder.manifest = self.manifest
        recorder.rounds[(ACCOUNT, 1)] = {}
        recorder.proofs = {(ACCOUNT, 1, name): {} for name in ("attestation", "permissions")}
        self.assertTrue(recorder.context(request)["canvasTransferPassed"])
        before = self.snapshot()
        replay = RuntimeEvidence(verification.ReadOnlyEvidence(self.root), MODES)
        replay.manifest, replay.rounds, replay.proofs = self.manifest, recorder.rounds, recorder.proofs
        self.assertTrue(replay.context(request)["canvasTransferPassed"])
        self.assertEqual(recorder.transfer_samples, replay.transfer_samples)
        self.assertEqual(before, self.snapshot())

    def context_file(self, account, context):
        path = self.root / f"fingerprint-context-{account}-1-{context}.json"
        path.write_text("{}")
        path.chmod(0o600)

    def test_all_three_canvas_contexts_replay_after_their_native_proofs(self):
        contexts = ("canvasTransferOop", "canvasTransferMain", "canvasTransferIframe", "permissions", "oopProof", "attestation")
        for context in contexts:
            self.context_file(ACCOUNT, context)
        before = self.snapshot()
        with patch.object(verification, "RuntimeEvidence", RecordingEvidence):
            result = verification.extra_contexts(self.root, self.manifest, {}, {})
        self.assertEqual(result, ["attestation", "permissions", "oopProof", "canvasTransferMain",
                                  "canvasTransferIframe", "canvasTransferOop"])
        self.assertEqual(before, self.snapshot())

    def test_unknown_context_and_oversized_canvas_file_are_rejected(self):
        self.context_file(ACCOUNT, "canvasTransfersMain")
        with self.assertRaisesRegex(ValueError, "canonical"):
            verification.extra_contexts(self.root, self.manifest, {}, {})
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            path = root / f"fingerprint-context-{ACCOUNT}-1-canvasTransferMain.json"
            path.write_text(json.dumps({"oversized": "x" * (2 * 1024 * 1024)}))
            path.chmod(0o600)
            with self.assertRaises(ValueError):
                verification.extra_contexts(root, self.manifest, {}, {})

    def test_selected_combined_context_count_is_bounded_at_106(self):
        combined = {**self.manifest, "virtual_media": True, "media_profile_version": 1,
                    "modes": {**MODES, "media": True}}
        for index in range(107):
            self.context_file(f"00000000-0000-0000-0000-{index:012x}", "canvasTransferMain")
        with self.assertRaisesRegex(ValueError, "bound"):
            verification.extra_contexts(self.root, combined, {}, {})
        self.assertEqual(len(list(self.root.glob("fingerprint-context-*"))), 107)


if __name__ == "__main__":
    unittest.main()
