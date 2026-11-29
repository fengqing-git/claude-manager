"""Check the private packaged-SDK descriptor and CMD boundary."""

import json
from pathlib import PureWindowsPath
import unittest

from toolchain_layout import combined_setenv, environment, setenv_files


class ToolchainLayoutTests(unittest.TestCase):
    def test_json_and_cmd_resolve_identical_x64_paths(self):
        installed = r"C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Tools\MSVC\14.44.35207\bin\Hostx64\x64"
        files = setenv_files(environment(installed))
        values = json.loads(files["SetEnv.x64.json"])["env"]
        root = r"D:\owned\portable-toolchain"
        cmd = files["SetEnv.cmd"].decode().replace("%cd%", root)
        for key in ("INCLUDE", "LIB", "LIBPATH", "PATH"):
            expected = ";".join(str(PureWindowsPath(root, *entry)) for entry in values[key])
            if key == "PATH":
                expected += ";%PATH%"
            self.assertIn(f'set "{key}={expected}"\r\n', cmd)
        self.assertIn('if not "%~1"=="/x64" exit /b 2', cmd)
        self.assertNotIn("10.0.26100.0", cmd)

    def test_rejects_foreign_and_cmd_interpreted_paths(self):
        for path in (r"\\host\share\bin", r"D:\foreign\bin", r"C:\VS\..\bin",
                     r"C:\VS%COMSPEC%\bin", r"C:\VS&echo\bin", 'C:\\VS\n\\bin', "relative"):
            with self.subTest(path=path), self.assertRaises(ValueError):
                environment(path)

    def test_optional_atl_is_explicit(self):
        values = environment(r"C:\VS\bin", atl=True)
        self.assertTrue(any("atlmfc" in entry for entry in values["INCLUDE"]))
        self.assertTrue(any("atlmfc" in entry for entry in values["LIB"]))

    def test_combined_setup_keeps_true_x86_libraries(self):
        x64 = environment(r"C:\VS\bin\Hostx64\x64")
        x86 = environment(r"C:\VS\bin\Hostx64\x86", cpu="x86")
        files = combined_setenv(x64, x86)
        for cpu in ("x86", "x64"):
            values = json.loads(files["SetEnv." + cpu + ".json"])["env"]
            self.assertTrue(all(entry[-1] == cpu for entry in values["LIB"]))
        self.assertIn(b'if "%~1"=="/x86" goto x86', files["SetEnv.cmd"])
        self.assertIn(b'if "%~1"=="/x64" goto x64', files["SetEnv.cmd"])

    def test_rejects_unsupported_architecture(self):
        with self.assertRaises(ValueError):
            environment(r"C:\VS\bin", cpu="arm64")


if __name__ == "__main__":
    unittest.main()
