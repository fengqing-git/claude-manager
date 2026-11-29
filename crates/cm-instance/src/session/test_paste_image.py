import io
import json
import os
from pathlib import Path
import stat
import struct
import tempfile
import unittest
import zlib

import paste_image

def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))


PNG = (
    b"\x89PNG\r\n\x1a\n"
    + chunk(b"IHDR", struct.pack(">IIBBBBB", 1, 1, 8, 6, 0, 0, 0))
    + chunk(b"IDAT", zlib.compress(b"\x00\xff\x00\x00\xff"))
    + chunk(b"IEND", b"")
)


def upload(token, create=True, png=PNG):
    return io.BytesIO(json.dumps({"session": token, "create": create}).encode() + b"\n" + png)


class PasteImageTests(unittest.TestCase):
    def test_saves_real_png_with_private_modes_and_separate_session_paths(self):
        with tempfile.TemporaryDirectory() as base:
            first = paste_image.save(upload("a" * 32), base)["path"]
            second = paste_image.save(upload("b" * 32), base)["path"]
            self.assertNotEqual(Path(first).parent, Path(second).parent)
            self.assertEqual(Path(first).read_bytes(), PNG)
            self.assertEqual(stat.S_IMODE(os.stat(first).st_mode), 0o600)
            self.assertEqual(stat.S_IMODE(os.stat(Path(first).parent).st_mode), 0o700)
            paste_image.clean("a" * 32, base)
            self.assertFalse(Path(first).exists())
            self.assertEqual(Path(second).read_bytes(), PNG)
            paste_image.clean("b" * 32, base)
            self.assertEqual(os.listdir(base), [])

    def test_rejects_symlinks_traversal_bad_formats_and_oversized_bytes(self):
        with tempfile.TemporaryDirectory() as base, tempfile.TemporaryDirectory() as foreign:
            Path(base, "cm-paste-" + "a" * 32).symlink_to(foreign, target_is_directory=True)
            for source in [
                upload("a" * 32, False), upload("../foreign"), upload("c" * 32, png=b"GIF89a"),
                upload("d" * 32, png=b"\x89PNG\r\n\x1a\n" + b"x" * paste_image.MAX_BYTES),
            ]:
                with self.assertRaises((OSError, ValueError)):
                    paste_image.save(source, base)
            self.assertEqual(os.listdir(foreign), [])
            self.assertEqual(len(os.listdir(base)), 1)

    def test_cleanup_refuses_unexpected_files_and_never_recurses(self):
        with tempfile.TemporaryDirectory() as base:
            png = paste_image.save(upload("e" * 32), base)["path"]
            unexpected = Path(png).parent / "other"
            unexpected.write_text("preserve")
            with self.assertRaises(ValueError):
                paste_image.clean("e" * 32, base)
            self.assertEqual(unexpected.read_text(), "preserve")
            self.assertEqual(Path(png).read_bytes(), PNG)


if __name__ == "__main__":
    unittest.main()
