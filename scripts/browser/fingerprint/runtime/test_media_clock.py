"""Public-clock quantization checks do not establish native capture acceptance."""

import copy
import math
import unittest

from .media_audio import check_audio, check_encoded_audio
from .media_clock import check_public_clock
from .media_lifecycle import video as lifecycle_video
from .media_video import check_video
from .test_media_fixtures import audio, encoded_audio, observation


def quantized(count, numerator=10000, denominator=1):
    return [1000000 + ((index * numerator // denominator) // 100 + index % 2) * 100
            - (1 if index % 3 == 0 else 0) for index in range(count)]


class PublicMediaClockTests(unittest.TestCase):
    def test_coarse_bucket_edges_and_audio_integer_conversion_are_accepted(self):
        for count in (8, 64, 96):
            stamps = quantized(count)
            result = check_public_clock(stamps, 10000)
            self.assertEqual(result["public_resolution_us"], 100)
            self.assertLessEqual(result["residual_range_us"], 202)
        stamps = [1000000 + index * 10000 + (-100, 100, 0)[index % 3] for index in range(96)]
        self.assertEqual(check_public_clock(stamps, 10000)["residual_range_us"], 200)

    def test_fractional_video_period_is_checked_without_float_cancellation(self):
        stamps = [1000000 + round(index * 1000000 / 30 / 100) * 100 for index in range(8)]
        self.assertEqual({right - left for left, right in zip(stamps, stamps[1:])}, {33300, 33400})
        result = check_public_clock(stamps, 1000000, 30)
        self.assertLessEqual(result["residual_range_us"], 202)
        first = 2**53 - 1 - 950000
        stamps = [first + index * 10000 for index in range(96)]
        self.assertEqual(check_public_clock(stamps, 10000)["residual_range_us"], 0)
        self.assertEqual(check_public_clock([-1000000 + index * 10000 for index in range(96)], 10000)["residual_range_us"], 0)

    def test_whole_sequence_spread_has_one_fixed_bound_not_per_step_drift(self):
        for count, numerator, denominator, step in ((96, 10000, 1, 3), (64, 10000, 1, 4), (8, 1000000, 30, 40)):
            stamps = [1000000 + round(index * numerator / denominator) + index * step for index in range(count)]
            with self.subTest(count=count), self.assertRaises(ValueError):
                check_public_clock(stamps, numerator, denominator)

    def test_quantization_boundary_is_exact_and_a_large_single_offset_is_rejected(self):
        stamps = [1000000 + index * 10000 for index in range(96)]
        stamps[2] += 202
        self.assertEqual(check_public_clock(stamps, 10000)["residual_range_us"], 202)
        for offset in (203, 500, 10000):
            changed = list(stamps); changed[2] = 1020000 + offset
            with self.subTest(offset=offset), self.assertRaises(ValueError): check_public_clock(changed, 10000)

    def test_twenty_hz_missing_duplicate_or_out_of_order_frames_are_rejected(self):
        for failure in ("20hz", "missing", "duplicate", "reversed"):
            stamps = [round(index * 1000000 / 30) for index in range(8)]
            if failure == "20hz": stamps = [index * 50000 for index in range(8)]
            elif failure == "missing": stamps[4:] = [value + 33333 for value in stamps[4:]]
            elif failure == "duplicate": stamps[4] = stamps[3]
            else: stamps[3], stamps[4] = stamps[4], stamps[3]
            with self.subTest(failure=failure), self.assertRaises(ValueError): check_public_clock(stamps, 1000000, 30)

    def test_noninteger_nonfinite_or_unsafe_public_timestamps_are_rejected(self):
        for bad in (True, 1000000.0, math.nan, math.inf, None, "1000000", 2**53, -(2**53)):
            stamps = [1000000 + index * 10000 for index in range(8)]; stamps[0] = bad
            with self.subTest(bad=bad), self.assertRaises(ValueError): check_public_clock(stamps, 10000)
        for stamps in ([], [1], list(range(97))):
            with self.subTest(length=len(stamps)), self.assertRaises(ValueError): check_public_clock(stamps, 10000)

    def test_audio_raw_and_processed_paths_share_the_whole_clock_model(self):
        actual = audio()
        for frame, stamp in zip(actual["frames"], quantized(96)): frame["timestamp"] = stamp
        self.assertEqual(check_audio(actual)["sample_clock_hz"], 48000)
        for count in (8, 64):
            actual = encoded_audio(count)
            for frame, stamp in zip(actual["frames"], quantized(count)): frame["timestamp"] = stamp
            self.assertEqual(check_encoded_audio(actual, count, signal=count == 64)["sample_clock_hz"], 48000)
            actual["frames"][2]["timestamp"] += 500
            with self.assertRaises(ValueError): check_encoded_audio(actual, count, signal=count == 64)

    def test_video_and_lifecycle_use_real_integer_clocks_with_unchanged_wall_limits(self):
        frames = observation()["sample"]["value"]["frames"]["value"]
        for frame, stamp in zip(frames, quantized(8, 1000000, 30)): frame["timestamp"] = stamp
        self.assertEqual(check_video(frames)["timestamp_cadence_hz"], 30)
        for count in (2, 4):
            values = copy.deepcopy(frames[:count])
            for frame in values: frame.pop("pixels", None)
            self.assertEqual(lifecycle_video(values, count)["frames"], count)
            for frame in values: frame["observedAt"] = 0
            with self.assertRaises(ValueError): lifecycle_video(values, count)
        changed = copy.deepcopy(frames)
        for frame in changed: frame["observedAt"] = 1000
        with self.assertRaises(ValueError): check_video(changed)

    def test_quantized_clock_does_not_allow_wrong_real_rate_pcm_geometry_or_wall_time(self):
        for failure in ("rate", "channels", "wall"):
            value = encoded_audio()
            for frame, stamp in zip(value["frames"], quantized(64)): frame["timestamp"] = stamp
            if failure == "rate": value["frames"][0]["sampleRate"] = 44100
            elif failure == "channels": value["frames"][0]["numberOfChannels"] = 2
            else:
                for frame in value["frames"]: frame["observedAt"] = 1000
            with self.subTest(failure=failure), self.assertRaises(ValueError): check_encoded_audio(value, 64)


if __name__ == "__main__":
    unittest.main()
