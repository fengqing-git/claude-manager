import base64
import json
from pathlib import Path
from types import SimpleNamespace
import unittest
import urllib.request

from image_api import DUMMY_KEY, FixtureApi, images
from image_png import create, fingerprint
from image_probe import ANSI, environment, flags


class ImageProbeTests(unittest.TestCase):
    def test_read_tool_is_present_so_the_probe_does_not_disable_file_attachments(self):
        argv = flags(Path("/tmp/public-claude"), Path("/tmp/own-fixture"))
        self.assertEqual(argv[argv.index("--tools") + 1], "Read")
        self.assertNotIn("--disallowedTools", argv)
        self.assertIn("--bare", argv)
        self.assertEqual(argv[argv.index("--setting-sources") + 1], "")

    def test_environment_does_not_reset_home_or_inherit_credentials(self):
        env = environment(Path("/tmp/cm-fixture"), SimpleNamespace(url="http://127.0.0.1:12345"))
        for name in ["HOME", "home", "CODEX_HOME", "USER", "LOGNAME", "SHELL", "ANTHROPIC_AUTH_TOKEN", "CLAUDE_CODE_OAUTH_TOKEN", "ANTHROPIC_PROFILE", "AWS_PROFILE"]:
            self.assertNotIn(name, env)
        self.assertEqual(env["ANTHROPIC_API_KEY"], DUMMY_KEY)
        self.assertEqual(env["CLAUDE_CONFIG_DIR"], "/tmp/cm-fixture/config")

    def test_pngs_have_valid_pixels_crc_and_distinct_nonces(self):
        first = fingerprint(create("fixture-one"))
        second = fingerprint(create("fixture-two"))
        self.assertNotEqual(first["rgbaSha256"], second["rgbaSha256"])
        invalid = bytearray(create("fixture-one"))
        invalid[-5] ^= 1
        with self.assertRaises(ValueError):
            fingerprint(invalid)

    def test_image_detection_requires_image_bytes_not_a_textual_path(self):
        png = create("fixture")
        content = [{"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": base64.b64encode(png).decode()}}]
        self.assertEqual(images(content), [fingerprint(png)])
        self.assertEqual(images([{"type": "text", "text": "/tmp/image.png"}]), [])

    def test_stripping_hyperlinks_does_not_remove_the_image_chip(self):
        output = b"\x1b]8;;file:///tmp/image.png\x1b\\[Image #1]\x1b]8;;\x1b\\"
        self.assertEqual(ANSI.sub(b"", output), b"[Image #1]")

    def test_fake_api_returns_fixed_sse_and_records_only_image_metadata(self):
        api = FixtureApi()
        try:
            png = create("fixture-api")
            body = {"stream": True, "messages": [{"role": "user", "content": [{"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": base64.b64encode(png).decode()}}]}]}
            request = urllib.request.Request(api.url + "/v1/messages", json.dumps(body).encode(), {"x-api-key": DUMMY_KEY, "Content-Type": "application/json"})
            opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
            response = opener.open(request, timeout=3).read()
            self.assertIn(b"event: message_stop", response)
            self.assertEqual(api.receipts[0]["images"], [fingerprint(png)])
            self.assertNotIn("data", api.receipts[0]["images"][0])
        finally:
            api.close()


if __name__ == "__main__":
    unittest.main()
