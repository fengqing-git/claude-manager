import unittest

from gn_runtime import parse_description, runtime_relative


class GnRuntimeDescriptionTests(unittest.TestCase):
    def test_runtime_paths_are_relative_to_the_owned_output(self):
        self.assertEqual(runtime_relative("chrome.exe").as_posix(), "chrome.exe")
        self.assertEqual(runtime_relative(r"locales\en-US.pak").as_posix(), "locales/en-US.pak")

    def test_runtime_paths_reject_roots_drives_streams_devices_and_aliases(self):
        for name in ("", ".", r"\outside.dll", "/outside.dll", r"\\server\share\outside.dll",
                     "D:/outside.dll", "D:outside.dll", "dir/../outside.dll", "chrome.exe:stream",
                     "CON.dll", "dir/com1", "chrome.exe.", "chrome.exe ", "bad\0.dll", "a" * 1025):
            with self.subTest(name=name), self.assertRaises(ValueError):
                runtime_relative(name)

    def test_accepts_the_exact_target_map(self):
        self.assertEqual(parse_description(b'{"//chrome:chrome":{"runtime_deps":["chrome.exe","base.dll"]}}'),
                         ["chrome.exe", "base.dll"])

    def test_accepts_the_real_owned_fixture_shape_only_for_its_exact_label(self):
        self.assertEqual(parse_description(b'{"//:sample":{"runtime_deps":["../payload.txt"]}}', "//:sample"),
                         ["../payload.txt"])

    def test_rejects_unknown_targets_properties_and_the_old_flat_assumption(self):
        for data in (b'["chrome.exe"]', b'{"//other:chrome":{"runtime_deps":["chrome.exe"]}}',
                     b'{"//chrome:chrome":{"runtime_deps":["chrome.exe"],"type":"executable"}}',
                     b'{"//chrome:chrome":{"runtime_deps":["chrome.exe"]},"//extra:target":{}}',
                     b'{"//chrome:chrome(//other:toolchain)":{"runtime_deps":["chrome.exe"]}}'):
            with self.subTest(data=data), self.assertRaises(ValueError):
                parse_description(data)

    def test_rejects_duplicate_or_escaped_duplicate_json_keys(self):
        for data in (b'{"//chrome:chrome":{},"//chrome:chrome":{"runtime_deps":["chrome.exe"]}}',
                     b'{"//chrome:chrome":{"runtime_deps":["chrome.exe"],"runtime_\\u0064eps":["other"]}}'):
            with self.subTest(data=data), self.assertRaisesRegex(ValueError, "Repeated"):
                parse_description(data)

    def test_rejects_warning_text_invalid_utf8_nonfinite_and_wrong_list_values(self):
        for data in (b'WARNING\n{"//chrome:chrome":{"runtime_deps":["chrome.exe"]}}', b'\xff',
                     b'{"//chrome:chrome":{"runtime_deps":[NaN]}}',
                     b'{"//chrome:chrome":{"runtime_deps":[]}}',
                     b'{"//chrome:chrome":{"runtime_deps":[1]}}'):
            with self.subTest(data=data), self.assertRaises(ValueError):
                parse_description(data)


if __name__ == "__main__":
    unittest.main()
