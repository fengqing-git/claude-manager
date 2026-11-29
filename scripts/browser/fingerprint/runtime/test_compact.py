"""Exercise source transformation semantics and fixed private-source limits."""

import json
import subprocess
import unittest
from unittest.mock import patch

from .compact import compact_script


class CompactProbeTests(unittest.TestCase):
    def evaluate(self, source):
        result = subprocess.run(["node", "--input-type=module", "-e",
            "const fn=(" + source + ");process.stdout.write(JSON.stringify(await fn()));"],
            capture_output=True, text=True, check=True, timeout=10)
        return json.loads(result.stdout)

    def test_strings_regex_templates_unicode_and_line_terminators_keep_their_meaning(self):
        source = '''(async function ownedProbe() {
          const url = "https://example.com/a//b";
          const pattern = /a\\/\\/b/;
          const text = `中文 😀 ${url}`;
          const boundary = () => { return
            { different: true }; };
          return { url, matches: pattern.test(url), text,
                   boundary: boundary() ?? "undefined" };
        })'''
        result = compact_script(source)
        self.assertLess(len(result), len(source))
        self.assertEqual(self.evaluate(source), self.evaluate(result))

    def test_function_and_property_names_are_not_mangled(self):
        source = '(async function accountCanvasProbe() { return { supported: true }; })'
        result = compact_script(source)
        self.assertIn("accountCanvasProbe", result)
        self.assertIn("supported", result)
        self.assertEqual(self.evaluate(result), {"supported": True})

    def test_invalid_sources_fail_before_they_can_be_used_as_owned_probes(self):
        for source in ("", "\0", "a" * 65537, "async function ("):
            with self.subTest(source=source[:30]), self.assertRaises(ValueError):
                compact_script(source)

    def test_failed_or_oversized_transformer_output_is_not_accepted(self):
        compact_script.cache_clear()
        for code, output in ((1, "x"), (0, ""), (0, "a" * 65537)):
            with patch("subprocess.run", return_value=subprocess.CompletedProcess([], code, output, "")):
                with self.assertRaises(ValueError):
                    compact_script("() => 17")
        compact_script.cache_clear()


if __name__ == "__main__":
    unittest.main()
