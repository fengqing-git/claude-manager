import hashlib
import struct
from pathlib import Path
import tempfile
import unittest

from cli_guest import inspect


class UploadInspectionTests(unittest.TestCase):
    def test_reports_only_hash_and_dimensions_for_one_private_upload(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory) / ('cm-paste-' + 'a' * 32)
            root.mkdir(mode=0o700)
            png = b'\x89PNG\r\n\x1a\n' + struct.pack('>I', 13) + b'IHDR' + struct.pack('>II', 2, 3)
            path = root / ('b' * 32 + '.png')
            path.write_bytes(png)
            path.chmod(0o600)
            result = inspect(Path(directory))
            self.assertEqual(result['roots'], 1)
            self.assertEqual(result['files'], [{'bytes': len(png), 'sha256': hashlib.sha256(png).hexdigest(), 'width': 2, 'height': 3, 'mode': '0600'}])

    def test_rejects_links_and_multiple_uploads(self):
        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory)
            (base / ('cm-paste-' + 'a' * 32)).symlink_to(base)
            with self.assertRaises(ValueError):
                inspect(base)
            (base / ('cm-paste-' + 'b' * 32)).mkdir(mode=0o700)
            with self.assertRaises(ValueError):
                inspect(base)

    def test_empty_after_cleanup_is_not_an_image(self):
        with tempfile.TemporaryDirectory() as directory:
            self.assertEqual(inspect(Path(directory)), {'roots': 0, 'files': []})


if __name__ == '__main__':
    unittest.main()
