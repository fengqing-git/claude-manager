import hashlib
import unittest

from default_script import ORIGINAL_LINE, render


class DefaultScriptTests(unittest.TestCase):
    def setUp(self):
        self.original = b'buildconfig = "//build/config/BUILDCONFIG.gn"\n' + ORIGINAL_LINE + b'root = "//:"\n'
        self.digest = hashlib.sha256(self.original).hexdigest()

    def test_changes_only_the_single_interpreter_line(self):
        result = render(self.original, r"D:\owned\gn-python.exe", self.digest)
        expected = self.original.replace(ORIGINAL_LINE, b'script_executable = "D:/owned/gn-python.exe"\n')
        self.assertEqual(result, expected)

    def test_rejects_changed_original_and_duplicate_or_absent_anchor(self):
        with self.assertRaisesRegex(ValueError, "preserved original"):
            render(self.original, r"D:\owned\gn-python.exe")
        for data in (self.original + ORIGINAL_LINE, b'root = "//:"\n'):
            with self.subTest(data=data), self.assertRaisesRegex(ValueError, "exactly one"):
                render(data, r"D:\owned\gn-python.exe", hashlib.sha256(data).hexdigest())

    def test_rejects_nonliteral_or_nonabsolute_dispatcher_paths(self):
        for name in (r"relative\gn.exe", r"D:gn.exe", r"D:\owned\..\gn.exe", "D:/x$var.exe",
                     'D:/x".exe', "D:/x\n.exe", "D:/x\0.exe"):
            with self.subTest(name=name), self.assertRaisesRegex(ValueError, "absolute literal"):
                render(self.original, name, self.digest)


if __name__ == "__main__":
    unittest.main()
