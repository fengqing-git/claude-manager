import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import unittest
from unittest.mock import patch

from cdp import MAX_MESSAGE, PipeClient, ProtocolError
from checks import byte_digest


class PipeTests(unittest.TestCase):
    def setUp(self):
        reader, self.reply = os.pipe()
        self.request, writer = os.pipe()
        self.client = PipeClient(reader, writer)

    def tearDown(self):
        self.client.close()
        os.close(self.reply)
        os.close(self.request)

    def answer(self, message):
        os.write(self.reply, json.dumps(message).encode() + b"\0")

    def test_matches_private_pipe_response_and_skips_events(self):
        self.answer({"method": "Target.created", "params": {}})
        self.answer({"id": 1, "result": {"answer": 42}})
        self.assertEqual(self.client.call("Browser.getVersion"), {"answer": 42})
        request = json.loads(os.read(self.request, 4096).rstrip(b"\0"))
        self.assertEqual(request["method"], "Browser.getVersion")
        self.assertEqual(self.client.events_seen, 1)

    def test_rejects_reply_from_another_session(self):
        self.answer({"id": 1, "sessionId": "other", "result": {}})
        with self.assertRaises(ProtocolError):
            self.client.call("Runtime.evaluate", session="own")

    def test_event_observer_does_not_consume_command_replies(self):
        events = []
        self.client.event_handler = events.append
        self.answer({"method": "Security.visibleSecurityStateChanged", "params": {"value": "secure"}})
        self.answer({"id": 1, "result": {"answer": 42}})
        self.assertEqual(self.client.call("Browser.getVersion"), {"answer": 42})
        self.assertEqual(len(events), 1)
        self.assertNotIn("id", events[0])

    def test_redacts_upstream_error_payload(self):
        self.answer({"id": 1, "error": {"message": "private-token-and-query"}})
        with self.assertRaises(ProtocolError) as context:
            self.client.call("Browser.getVersion")
        self.assertNotIn("private-token", str(context.exception))

    def test_rejects_empty_and_non_object_frames(self):
        for frame in (b"\0", b"[]\0"):
            os.write(self.reply, frame)
            with self.assertRaises(ProtocolError):
                self.client.call("Browser.getVersion")

    def test_bounded_read_times_out(self):
        with self.assertRaises(TimeoutError):
            self.client.call("Browser.getVersion", timeout=0.01)

    def test_event_flood_cannot_extend_the_response_deadline(self):
        self.client.buffer.extend(b'{"method":"Target.created"}\0' * 100)
        import time
        with self.assertRaises(TimeoutError):
            self.client._receive(time.monotonic() - 1)

    def test_bounded_write_times_out_when_the_browser_does_not_read(self):
        with self.assertRaises(TimeoutError):
            self.client.call("Runtime.evaluate", {"expression": "x" * 200000}, timeout=0.01)

    def test_rejects_oversized_outgoing_probe(self):
        with self.assertRaises(ProtocolError):
            self.client.call("Runtime.evaluate", {"expression": "x" * MAX_MESSAGE})

    def test_fragmented_reply(self):
        def deliver():
            os.read(self.request, 4096)
            for part in (b'{"id":1,', b'"result":{}}', b'\0'):
                os.write(self.reply, part)
        thread = threading.Thread(target=deliver)
        thread.start()
        self.assertEqual(self.client.call("Browser.getVersion"), {})
        thread.join(timeout=1)
        self.assertFalse(thread.is_alive())

    def test_pixel_samples_reject_booleans_and_wrong_bounds(self):
        for value in ([True], [-1], [256], [], [0] * 65537):
            with self.assertRaises(ValueError):
                byte_digest(value)


@unittest.skipUnless(sys.platform == "darwin", "requires real macOS posix_spawn flags")
class LauncherTests(unittest.TestCase):
    def test_maps_both_managed_sockets_without_clobbering_devtools_pipes(self):
        import socket
        with tempfile.TemporaryDirectory(prefix="cm-browser-managed-fds-") as directory:
            root = Path(directory)
            launcher = root / "launcher"
            child = root / "child"
            source = root / "child.c"
            source.write_text(
                '#include <unistd.h>\nint main(void){char c=0;'
                'if(read(3,&c,1)!=1||c!=42)return 3;'
                'if(read(5,&c,1)!=1||c!=43)return 5;'
                'if(read(6,&c,1)!=1||c!=44)return 6;'
                'if(write(4,"ok",2)!=2)return 4;return 0;}\n')
            for input_, output in ((Path(__file__).with_name("pipe_launcher.c"), launcher), (source, child)):
                subprocess.run(["/usr/bin/xcrun", "clang", "-std=c11", "-Wall", "-Wextra", "-Werror",
                                str(input_), "-o", str(output)], check=True, capture_output=True)
            receive, child_write = os.pipe()
            child_read, send = os.pipe()
            control, child_control = socket.socketpair()
            network, child_network = socket.socketpair()
            try:
                sources = (child_read, child_write, child_control.fileno(), child_network.fileno())
                process = subprocess.Popen([str(launcher), *map(str, sources), "--", str(child)],
                                           pass_fds=sources, close_fds=True,
                                           stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                                           stderr=subprocess.PIPE)
                os.write(send, bytes([42]))
                control.sendall(bytes([43]))
                network.sendall(bytes([44]))
                _, error = process.communicate(timeout=5)
                self.assertEqual(process.returncode, 0, error)
                self.assertEqual(os.read(receive, 10), b"ok")
            finally:
                for descriptor in (receive, child_write, child_read, send):
                    os.close(descriptor)
                for stream in (control, child_control, network, child_network):
                    stream.close()

    def test_constructor_releases_private_pipes_if_process_creation_fails(self):
        from browser import Browser
        with tempfile.TemporaryDirectory(prefix="cm-browser-launch-failure-") as directory:
            root = Path(directory)
            profile = root / "profile"
            profile.mkdir(mode=0o700)
            before = set(os.listdir("/dev/fd"))
            with patch("browser.subprocess.Popen", side_effect=OSError("fixture launch failure")):
                with self.assertRaises(OSError):
                    Browser(root / "unused-core", root / "unused-launcher", profile, root)
            self.assertEqual(set(os.listdir("/dev/fd")), before)

    def test_constructor_closes_its_log_if_permission_setup_fails(self):
        from browser import Browser
        with tempfile.TemporaryDirectory(prefix="cm-browser-log-failure-") as directory:
            root = Path(directory)
            profile = root / "profile"
            profile.mkdir(mode=0o700)
            before = set(os.listdir("/dev/fd"))
            with patch("browser.os.chmod", side_effect=PermissionError("fixture chmod failure")):
                with self.assertRaises(PermissionError):
                    Browser(root / "unused-core", root / "unused-launcher", profile, root)
            self.assertEqual(set(os.listdir("/dev/fd")), before)

    def test_maps_private_pipes_and_closes_unlisted_descriptors(self):
        import fcntl
        with tempfile.TemporaryDirectory(prefix="cm-browser-fd-test-") as directory:
            root = Path(directory)
            launcher = root / "launcher"
            child = root / "child"
            source = root / "child.c"
            source.write_text(
                '#include <fcntl.h>\n#include <stdlib.h>\n#include <unistd.h>\n'
                'int main(int argc,char **argv){char c=0;if(argc!=2)return 1;'
                'if(fcntl(atoi(argv[1]),F_GETFD)!=-1)return 2;'
                'if(read(3,&c,1)!=1||c!=42)return 3;'
                'if(write(4,"ok",2)!=2)return 4;return 0;}\n')
            for input_, output in ((Path(__file__).with_name("pipe_launcher.c"), launcher), (source, child)):
                subprocess.run(["/usr/bin/xcrun", "clang", "-std=c11", "-Wall", "-Wextra", "-Werror",
                                str(input_), "-o", str(output)], check=True, capture_output=True)
            receive, child_write = os.pipe()
            child_read, send = os.pipe()
            leak = fcntl.fcntl(send, fcntl.F_DUPFD_CLOEXEC, 100)
            try:
                process = subprocess.Popen(
                    [str(launcher), str(child_read), str(child_write), "-", "-", "--",
                     str(child), str(leak)], pass_fds=(child_read, child_write, leak),
                    close_fds=True, stdin=subprocess.DEVNULL,
                    stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
                os.write(send, bytes([42]))
                _, error = process.communicate(timeout=5)
                self.assertEqual(process.returncode, 0, error)
                self.assertEqual(os.read(receive, 10), b"ok")
            finally:
                for fd in (receive, child_write, child_read, send, leak):
                    os.close(fd)


if __name__ == "__main__":
    unittest.main()
