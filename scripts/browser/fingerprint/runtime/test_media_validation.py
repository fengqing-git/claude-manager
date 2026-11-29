"""Meaningful negative media cases; synthetic fixtures never count as real acceptance."""

import copy
import unittest

from .media_audio import check_audio
from .media_png import decode_png
from .media_video import copied_pixels
from .media_validation import bounded, validate
from .test_media_fixtures import audio, manifest, observation, png, proofs, video_pixels


class VirtualMediaValidationTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.value = observation()

    def checked(self, value=None, role="main", native=None):
        return validate(value if value is not None else self.value, role, manifest(), native or proofs())

    def test_real_storage_math_and_declared_identity_are_separate_and_immutable(self):
        before = copy.deepcopy(self.value)
        result = self.checked()
        self.assertTrue(result["ready"])
        self.assertEqual(set(result["identities"]), {kind + suffix for kind in
            ("audioinput", "videoinput", "audiooutput") for suffix in (".id", ".alias")})
        self.assertEqual(result["coverage"]["audio_frames"]["actual_pcm_samples"], 46080)
        self.assertEqual(self.value, before)

    def test_same_origin_and_real_oop_proofs_cannot_be_replaced_with_main(self):
        for role in ("iframe", "oopif"):
            value = observation(role=role)
            self.assertTrue(self.checked(value, role)["ready"])
            value["native"]["frameId"] = "main-target"
            with self.subTest(role=role), self.assertRaises(ValueError): self.checked(value, role)

    def test_source_hash_origin_policy_activation_and_permissions_are_required(self):
        for field, replacement in (("privateMediaSampleSha256", "c" * 64), ("origin", "https://wrong.test"),
                                   ("parentPolicy", "camera *"), ("executionContextId", True)):
            value = copy.deepcopy(self.value); value["native"][field] = replacement
            with self.subTest(field=field), self.assertRaises(ValueError): self.checked(value)
        for field, replacement in (("active", False), ("visible", False), ("permissions", {}),
                                   ("policy", {"camera": False, "microphone": True})):
            value = copy.deepcopy(self.value); value["sample"]["realm"][field] = replacement
            with self.subTest(field=field), self.assertRaises(ValueError): self.checked(value)
        native = proofs(); del native["attestation"]
        with self.assertRaises(ValueError): self.checked(native=native)
        native = proofs(); native["attestation"]["nativeFlags"]["fakeDevice"] = 1
        with self.assertRaises(ValueError): self.checked(native=native)

    def test_physical_counts_ids_labels_groups_and_selected_track_are_not_accepted(self):
        for failure in ("count", "raw_id", "serial_label", "group", "track_id", "track_label"):
            value = copy.deepcopy(self.value); payload = value["sample"]["value"]
            if failure == "count": payload["after"].append(copy.deepcopy(payload["after"][0]))
            elif failure == "raw_id": payload["after"][0]["deviceId"] = "default"
            elif failure == "serial_label": payload["after"][0]["label"] = "Hardware serial 1234"
            elif failure == "group": payload["after"][0]["groupId"] = "d" * 64
            elif failure == "track_id": payload["tracks"][0]["settings"]["deviceId"] = "d" * 64
            else: payload["tracks"][0]["label"] = "Another microphone"
            with self.subTest(failure=failure), self.assertRaises(ValueError): self.checked(value)

    def test_device_and_track_capabilities_must_match_the_actual_profile(self):
        for location, field in (("tracks", "sampleRate"), ("inputCapabilities", "sampleRate")):
            value = copy.deepcopy(self.value)
            value["sample"]["value"][location][0]["capabilities"][field]["max"] = 96000
            with self.subTest(location=location), self.assertRaises(ValueError): self.checked(value)
        value = copy.deepcopy(self.value)
        value["sample"]["value"]["tracks"][0]["capabilities"]["echoCancellation"].append("all")
        with self.assertRaises(ValueError): self.checked(value)
        for field, replacement in (("autoGainControl", [False]), ("voiceIsolation", [True]), ("hardwareSerial", "private")):
            value = copy.deepcopy(self.value)
            value["sample"]["value"]["tracks"][0]["capabilities"][field] = replacement
            with self.subTest(field=field), self.assertRaises(ValueError): self.checked(value)
        value = copy.deepcopy(self.value)
        value["sample"]["value"]["tracks"][1]["capabilities"]["zoom"] = {"min": 1, "max": 4}
        with self.assertRaises(ValueError): self.checked(value)

    def test_exact_ideal_reject_and_getconstraints_cannot_be_self_attested(self):
        for failure in ("exact", "ideal", "reject", "constraint_name", "original_constraints", "ptz"):
            value = copy.deepcopy(self.value); payload = value["sample"]["value"]
            if failure == "exact": payload["applyExact"]["value"]["video"]["width"] = 1280
            elif failure == "ideal": payload["ideal"]["value"]["audio"]["sampleRate"] = 44100
            elif failure == "reject": payload["incompatibleExact"] = {"status": "fulfilled", "value": True}
            elif failure == "constraint_name": payload["incompatibleAudio"]["error"]["constraint"] = "width"
            elif failure == "original_constraints": payload["tracks"][0]["constraints"]["sampleRate"] = {"exact": 44100}
            else: payload["unsupportedPtz"] = {"status": "fulfilled", "value": True}
            with self.subTest(failure=failure), self.assertRaises(ValueError): self.checked(value)

    def test_video_requires_real_dimensions_cadence_storage_color_and_wall_read_times(self):
        for failure in ("dimensions", "timestamp", "wall20fps", "format", "color"):
            value = copy.deepcopy(self.value); frames = value["sample"]["value"]["frames"]["value"]
            if failure == "dimensions": frames[0]["codedWidth"] = 1280
            elif failure == "timestamp": frames[2]["timestamp"] += 5000
            elif failure == "wall20fps":
                for index, frame in enumerate(frames): frame["observedAt"] = 1000 + index * 50
            elif failure == "format": frames[0]["format"] = "NV12"
            else: frames[0]["colorSpace"]["transfer"] = "pq"
            with self.subTest(failure=failure), self.assertRaises(ValueError): self.checked(value)

    def test_microphone_checks_pcm_tone_not_just_declared_samplerate(self):
        for failure in ("silence", "wrong_clock", "timestamp", "nan", "audio_context"):
            value = audio()
            if failure == "silence":
                for frame in value["frames"]: frame["samples"] = [0] * 1920
            elif failure == "wrong_clock": value = audio(rate=44100)
            elif failure == "timestamp": value["frames"][1]["timestamp"] += 500
            elif failure == "nan": value["frames"][0]["samples"][:4] = [0, 0, 192, 127]
            else: value = {"contextSampleRate": 48000, "source": "AudioContext"}
            with self.subTest(failure=failure), self.assertRaises(ValueError): check_audio(value)

    def test_raw_video_planes_layout_actual_signal_and_same_frame_rgb_are_required(self):
        actual = video_pixels()
        checked = copied_pixels(actual)
        self.assertEqual(checked["bytes"], 460800)
        self.assertEqual(checked["maximum_rgb_rounding_error"], 0)
        for failure in ("missing", "size", "stride", "overlap", "invalid_byte", "monochrome", "alpha", "rgb", "grid", "visible", "rgb_stride", "source"):
            pixels = copy.deepcopy(actual)
            if failure == "missing": pixels.pop("bytes")
            elif failure == "size": pixels["allocationSize"] -= 1
            elif failure == "stride": pixels["layouts"][0]["stride"] = 320
            elif failure == "overlap": pixels["layouts"][1]["offset"] = 0
            elif failure == "invalid_byte": pixels["bytes"][0] = True
            elif failure == "monochrome": pixels["bytes"] = [128] * 460800
            elif failure == "alpha": pixels["rgbSamples"]["points"][0]["rgba"][3] = 0
            elif failure == "rgb": pixels["rgbSamples"]["points"][0]["rgba"] = [0, 0, 0, 255]
            elif failure == "grid": pixels["rgbSamples"]["points"][0]["x"] = 0
            elif failure == "visible": pixels["visibleRect"]["x"] = 1
            elif failure == "rgb_stride": pixels["rgbSamples"]["layout"]["stride"] = 1280
            else: pixels["source"] = "Canvas.getImageData"
            with self.subTest(failure=failure), self.assertRaises(ValueError): copied_pixels(pixels)

    def test_real_png_pixels_are_independently_decoded_for_rgb_and_rgba(self):
        for channels in (3, 4):
            result = decode_png(png(channels))
            self.assertEqual((result["width"], result["height"], result["channels"]), (640, 480, channels))
        bad = png(); bad[-5] ^= 1
        with self.assertRaises(ValueError): decode_png(bad)
        with self.assertRaises(ValueError): decode_png(png(width=320, height=240))

    def test_blob_reported_size_or_dimensions_do_not_replace_actual_png(self):
        for field, replacement in (("width", 1280), ("bytes", 1), ("png", [0] * 40)):
            value = copy.deepcopy(self.value); value["sample"]["value"]["photo"]["value"]["photo"][field] = replacement
            with self.subTest(field=field), self.assertRaises(ValueError): self.checked(value)

    def test_stop_eof_and_original_tracks_must_actually_end(self):
        for field in ("videoStop", "audioStop"):
            value = copy.deepcopy(self.value); value["sample"]["value"][field]["readableDone"] = False
            with self.subTest(field=field), self.assertRaises(ValueError): self.checked(value)
        value = copy.deepcopy(self.value); value["sample"]["value"]["stopped"][0]["state"] = "live"
        with self.assertRaises(ValueError): self.checked(value)

    def test_unavailable_audio_is_a_coverage_gap_and_never_a_pass(self):
        value = copy.deepcopy(self.value)
        value["sample"]["value"]["audioFrames"] = {"status": "not_exposed"}
        del value["sample"]["value"]["audioStop"]
        result = self.checked(value)
        self.assertFalse(result["ready"])
        self.assertIn("audio_frames:not_exposed", result["gaps"])

    def test_new_media_bounds_do_not_accept_nonfinite_excess_bytes_or_nodes(self):
        with self.assertRaises(ValueError): bounded({"a": float("nan")})
        with self.assertRaises(ValueError): bounded({"a": [999999999] * 260000, "b": [999999999] * 260000})
        with self.assertRaises(ValueError): bounded({str(index): [0] * 250001 for index in range(4)})


if __name__ == "__main__":
    unittest.main()
