"""Independent malformed/raw lifecycle cases; no browser or capture hardware."""

import base64
import copy
import json
import struct
import unittest

from .media_audio import check_encoded_audio
from .media_lifecycle import check
from .media_processed import check as processed
from .media_validation import devices, fulfilled, settings, validate
from .test_media_fixtures import encoded_audio, manifest, observation, proofs


class ExtendedMediaValidationTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.value = observation()

    def lifecycle(self, value=None):
        value = value or copy.deepcopy(self.value)
        payload = value["sample"]["value"]
        gaps = []
        result = check(payload["permissionLifecycle"], value["permissionLifecycle"], value["native"],
                       devices(payload["after"]), settings, gaps)
        return result, gaps

    def processing(self, value=None):
        value = value or copy.deepcopy(self.value)
        payload = value["sample"]["value"]
        audio = next(track for track in payload["tracks"] if track["kind"] == "audio")
        gaps = []
        result = processed(payload["processedAudio"], devices(payload["after"]),
                           audio["capabilities"]["echoCancellation"], settings, fulfilled, gaps)
        return result, gaps

    def test_processing_keeps_true_format_and_does_not_claim_echo_cancellation_effect(self):
        result, gaps = self.processing()
        self.assertFalse(gaps)
        self.assertEqual(result["enabled"]["actual_pcm_samples"], 64 * 480)
        self.assertEqual(result["remoteOnly"]["sample_clock_hz"], 48000)
        self.assertEqual(result["echo_effectiveness"], "not_verified_without_echo_reference")

    def test_true_processing_requests_settings_constraints_and_stop_must_match(self):
        for failure in ("aec", "agc", "ns", "constraint", "rate", "eof", "absent"):
            value = copy.deepcopy(self.value)
            item = value["sample"]["value"]["processedAudio"]["enabled"]["value"]
            if failure == "aec": item["settings"]["echoCancellation"] = False
            elif failure == "agc": item["settings"]["autoGainControl"] = False
            elif failure == "ns": item["settings"]["noiseSuppression"] = False
            elif failure == "constraint": item["constraints"]["echoCancellation"] = {"ideal": True}
            elif failure == "rate": item["settings"]["sampleRate"] = 44100
            elif failure == "eof": item["stop"]["readableDone"] = False
            else: item.pop("audioFrames")
            with self.subTest(failure=failure), self.assertRaises(ValueError): self.processing(value)

    def test_optional_remote_only_requires_true_capability_and_is_not_silently_skipped(self):
        value = copy.deepcopy(self.value); payload = value["sample"]["value"]
        payload["tracks"][0]["capabilities"]["echoCancellation"] = [True, False]
        with self.assertRaises(ValueError): self.processing(value)
        payload["processedAudio"]["remoteOnly"] = {"status": "not_supported"}
        result, gaps = self.processing(value)
        self.assertFalse(gaps)
        self.assertEqual(result["remoteOnly"]["status"], "not_offered_by_native_capability")
        value = copy.deepcopy(self.value)
        value["sample"]["value"]["processedAudio"]["remoteOnly"] = {"status": "not_supported"}
        with self.assertRaises(ValueError): self.processing(value)

    def test_processed_pcm_is_decoded_and_checked_for_finite_signal_and_both_clocks(self):
        for failure in ("silence", "nan", "rate", "clock", "wall", "format", "base64", "raw_size", "old_api"):
            value = encoded_audio()
            if failure == "silence":
                for frame in value["frames"]: frame["pcmBase64"] = base64.b64encode(bytes(1920)).decode()
            elif failure == "nan":
                raw = bytearray(base64.b64decode(value["frames"][0]["pcmBase64"]))
                raw[:4] = struct.pack("<f", float("nan")); value["frames"][0]["pcmBase64"] = base64.b64encode(raw).decode()
            elif failure == "rate": value["frames"][0]["sampleRate"] = 44100
            elif failure == "clock": value["frames"][2]["timestamp"] += 500
            elif failure == "wall":
                for frame in value["frames"]: frame["observedAt"] = 1000
            elif failure == "format": value["frames"][0]["numberOfChannels"] = 2
            elif failure == "base64": value["frames"][0]["pcmBase64"] = "!" * 2560
            elif failure == "raw_size": value["frames"][0]["pcmBase64"] = base64.b64encode(bytes(1919)).decode()
            else: value = {"source": "AudioContext", "frames": []}
            with self.subTest(failure=failure), self.assertRaises(ValueError): check_encoded_audio(value, 64)

    def test_revocation_requires_real_commands_events_eof_and_new_capture(self):
        result, gaps = self.lifecycle()
        self.assertFalse(gaps)
        self.assertEqual(result["trusted_ended_events"], 2)
        self.assertEqual(result["recovered_audio"]["actual_pcm_samples"], 64 * 480)
        self.assertEqual(result["driver_and_physical_unplug"], "not_tested")

    def test_native_permission_pair_nonce_frame_actions_and_cleanup_are_required(self):
        for failure in ("embed", "request", "frame", "context", "nonce", "action", "grant", "cleanup", "ready", "restore"):
            value = copy.deepcopy(self.value); native = value["permissionLifecycle"]
            if failure == "embed": native["embeddingOrigin"] = "https://example.org"
            elif failure == "request": native["origin"] = "https://example.org"
            elif failure == "frame": native["frameId"] = "other"
            elif failure == "context": native["executionContextId"] = True
            elif failure == "nonce": native["nonce"] = "not-native"
            elif failure == "action": native["actions"][0]["params"].pop("embeddedOrigin")
            elif failure == "grant": native["actions"][3]["params"]["setting"] = "denied"
            elif failure == "cleanup": native["privateCleanup"] = False
            elif failure == "ready": native["revokeReady"]["tracks"][0]["state"] = "ended"
            else: native["restoreReady"]["permissions"]["camera"] = "granted"
            with self.subTest(failure=failure), self.assertRaises(ValueError): self.lifecycle(value)

    def test_synthetic_events_manual_stop_or_successful_denied_capture_cannot_pass(self):
        for failure in ("trusted_ended", "trusted_permission", "eof", "live", "capture", "permission", "order", "event_clock"):
            value = copy.deepcopy(self.value); item = value["sample"]["value"]["permissionLifecycle"]["value"]
            revoked = item["revoked"]["value"]
            if failure == "trusted_ended": revoked["ended"][0]["trusted"] = False
            elif failure == "trusted_permission": item["permissionEvents"][0]["trusted"] = False
            elif failure == "eof": revoked["audioEOF"]["readableDone"] = False
            elif failure == "live": revoked["state"]["tracks"][0]["state"] = "live"
            elif failure == "capture": revoked["deniedCapture"] = {"status": "fulfilled", "value": True}
            elif failure == "permission": revoked["state"]["permissions"]["microphone"] = "granted"
            elif failure == "order": item["permissionEvents"].reverse()
            else: revoked["ended"][0]["observedAt"] = 10
            with self.subTest(failure=failure), self.assertRaises(ValueError): self.lifecycle(value)

    def test_recovered_frames_pcm_ids_and_settings_are_actual_new_capture(self):
        for failure in ("id", "dimensions", "video_clock", "video_wall", "pcm", "settings", "cached"):
            value = copy.deepcopy(self.value); result = value["sample"]["value"]["permissionLifecycle"]["value"]
            recovered = result["recovered"]["value"]
            if failure == "id": recovered["state"]["tracks"][0]["id"] = result["before"]["state"]["tracks"][0]["id"]
            elif failure == "dimensions": recovered["videoFrames"][0]["codedWidth"] = 1280
            elif failure == "video_clock": recovered["videoFrames"][2]["timestamp"] += 9000
            elif failure == "video_wall":
                for frame in recovered["videoFrames"]: frame["observedAt"] = 0
            elif failure == "pcm":
                for frame in recovered["audioFrames"]["frames"]: frame["pcmBase64"] = base64.b64encode(bytes(1920)).decode()
            elif failure == "settings": recovered["settings"]["audio"]["deviceId"] = "physical-id"
            else:
                for frame in recovered["audioFrames"]["frames"]: frame["observedAt"] -= 1000
            with self.subTest(failure=failure), self.assertRaises(ValueError): self.lifecycle(value)

    def test_missing_new_domains_are_gaps_and_old_native_pair_cannot_claim_new_oop(self):
        value = copy.deepcopy(self.value)
        payload = value["sample"]["value"]
        for key in ("processedAudio", "permissionLifecycle", "devicechangeBeforeLifecycle"): payload.pop(key)
        value.pop("permissionLifecycle"); value["native"].pop("permissionParameters")
        checked = validate(value, "main", manifest(), proofs())
        self.assertFalse(checked["ready"])
        self.assertIn("processed_audio:not_verified", checked["gaps"])
        self.assertIn("permission_lifecycle:not_verified", checked["gaps"])
        value = observation(role="oopif")
        value["native"]["permissionParameters"] = {"origin": "https://example.org"}
        with self.assertRaises(ValueError): validate(value, "oopif", manifest(), proofs())

    def test_unchanged_transport_bounds_include_extended_raw(self):
        size = len(json.dumps(self.value, separators=(",", ":")).encode())
        self.assertLess(size, 4 * 1024**2)
        result = validate(self.value, "main", manifest(), proofs())
        self.assertLess(len(json.dumps(result).encode()), 1024**2)
        self.assertEqual(set(result["identities"]), {kind + suffix for kind in ("audioinput", "videoinput", "audiooutput") for suffix in (".id", ".alias")})


if __name__ == "__main__":
    unittest.main()
