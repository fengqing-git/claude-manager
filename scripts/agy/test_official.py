"""Offline tests of the download: `python3 -I -m unittest discover -s scripts/agy -p 'test_*.py'`."""

import hashlib
import http.server
import io
from pathlib import Path
import shutil
import sys
import tarfile
import tempfile
import threading
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import official  # noqa: E402
import pin  # noqa: E402

PATH = "linux-arm/agy.tar.gz"


def packed(*names):
    data = io.BytesIO()
    with tarfile.open(fileobj=data, mode="w:gz") as tar:
        for name in names:
            info = tarfile.TarInfo(name)
            info.size, info.mode = 7, 0o644
            tar.addfile(info, io.BytesIO(b"program"))
    return data.getvalue()


class Google:
    """Has `data` under PATH, and notes from which byte on it is asked for."""

    def __init__(self, data):
        self.asked = asked = []

        class Handler(http.server.BaseHTTPRequestHandler):
            def log_message(self, *_):
                pass

            def do_GET(self):
                if self.path != f"/{PATH}":
                    return self.send_error(404)
                start = int((self.headers.get("Range") or "bytes=0-")[6:].split("-")[0])
                asked.append(start)
                self.send_response(206 if start else 200)
                if start:
                    self.send_header("Content-Range", f"bytes {start}-{len(data) - 1}/{len(data)}")
                self.send_header("Content-Length", str(len(data) - start))
                self.end_headers()
                self.wfile.write(data[start:])
                return None

        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.url = f"http://127.0.0.1:{self.server.server_port}"

    def close(self):
        self.server.shutdown()
        self.server.server_close()


@unittest.skipUnless(shutil.which("curl"), "needs curl")
class Download(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.target = Path(folder.name) / "1.2.3/agy.tar.gz"
        self.data = packed(official.MEMBER)
        self.google = Google(self.data)
        self.addCleanup(self.google.close)

    def package(self, data=None):
        data = self.data if data is None else data
        return pin.Package("aarch64", PATH, len(data), hashlib.sha512(data).hexdigest())

    def test_it_comes_once_and_is_unpacked_whole(self):
        for _ in range(2):
            self.assertEqual(official.download(self.package(), self.google.url, self.target).read_bytes(), self.data)
        self.assertEqual(self.google.asked, [0])
        place = official.unpack(self.target, self.target.parent / "unpacked")
        self.assertEqual([path.name for path in place.iterdir()], ["agy"])
        self.assertEqual((place / "agy").stat().st_mode & 0o777, 0o755)

    def test_it_goes_on_where_it_stopped(self):
        self.target.parent.mkdir()
        self.target.with_name("agy.tar.gz.partial").write_bytes(self.data[:50])
        official.download(self.package(), self.google.url, self.target)
        self.assertEqual((self.google.asked, self.target.read_bytes()), ([50], self.data))

    def test_another_one_than_the_expected_is_deleted(self):
        with self.assertRaisesRegex(SystemExit, "the SHA-512 differs"):
            official.download(self.package(self.data[:-1] + b"x"), self.google.url, self.target)
        self.assertEqual(list(self.target.parent.iterdir()), [])
        # One that was changed since is not believed either.
        self.target.write_bytes(self.data[:-1] + b"x")
        official.download(self.package(), self.google.url, self.target)
        self.assertEqual(self.target.read_bytes(), self.data)

    def test_a_package_that_is_made_in_another_way_is_not_unpacked(self):
        for names in (("agy",), (official.MEMBER, "more"), ("../antigravity",)):
            archive = self.target.with_name("other.tar.gz")
            archive.parent.mkdir(exist_ok=True)
            archive.write_bytes(packed(*names))
            with self.subTest(names), self.assertRaisesRegex(SystemExit, "made in another way"):
                official.unpack(archive, self.target.parent / "unpacked")
            self.assertFalse((self.target.parent / "unpacked").exists())


if __name__ == "__main__":
    unittest.main()
