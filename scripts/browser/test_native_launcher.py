"""Real local socket probes for the native macOS launcher's network policy."""

import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import tempfile
import unittest
import uuid

ROOT = Path(__file__).resolve().parents[2]


class NativeLauncherTest(unittest.TestCase):
    def execute(self, arguments, singleton):
        parent, child = socket.socketpair()
        parent.settimeout(20)
        process = None
        try:
            process = subprocess.Popen([*arguments, str(child.fileno())], pass_fds=(child.fileno(),),
                                       env=dict(os.environ, CM_CHROMIUM_SINGLETON_DIR=str(singleton)),
                                       stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
            child.close()
            self.assertEqual(parent.recv(5), b"probe")
            parent.sendall(b"ok")
            output, error = process.communicate(timeout=20)
            self.assertEqual(process.returncode, 0, error)
            return json.loads(output)
        finally:
            parent.close()
            child.close()
            if process is not None and process.poll() is None:
                process.kill()
                process.wait(timeout=5)

    def test_denies_ip_and_system_dns_but_keeps_private_unix(self):
        with tempfile.TemporaryDirectory(prefix="cm-launcher-") as directory:
            root = Path(directory)
            launcher = root / "Contents/MacOS/cm-browser-launcher"
            core = root / "Contents/Resources/browser/Chromium.app/Contents/MacOS/Chromium"
            launcher.parent.mkdir(parents=True)
            core.parent.mkdir(parents=True)
            subprocess.run(["xcrun", "clang", "-Wall", "-Wextra", "-Werror", "-O2",
                            str(ROOT / "macos/browser-launcher/main.c"), "-lsandbox",
                            "-o", str(launcher)], check=True)
            subprocess.run(["xcrun", "clang", "-Wall", "-Wextra", "-Werror",
                            str(ROOT / "macos/browser-launcher/probe.c"),
                            "-lsandbox",
                            "-o", str(core)], check=True)
            listeners = []
            singleton = Path('/private/tmp') / ('cm-browser-' + uuid.uuid4().hex)
            singleton.mkdir(mode=0o700)
            neighbor = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
            try:
                neighbor.bind(str(singleton / 'NeighborSocket'))
                neighbor.listen()
                neighbor.settimeout(0.2)
                for family, kind in [(socket.AF_INET, socket.SOCK_STREAM),
                                     (socket.AF_INET6, socket.SOCK_STREAM),
                                     (socket.AF_INET, socket.SOCK_DGRAM),
                                     (socket.AF_INET6, socket.SOCK_DGRAM)]:
                    listener = socket.socket(family, kind)
                    listener.bind(("127.0.0.1" if family == socket.AF_INET else "::1", 0))
                    if kind == socket.SOCK_STREAM:
                        listener.listen()
                    listener.settimeout(0.2)
                    listeners.append(listener)
                canary = root / "writable-canary"
                canary.write_bytes(b"")
                arguments = [str(core), *[str(s.getsockname()[1]) for s in listeners], str(canary.resolve()),
                             str(singleton / 'NeighborSocket')]
                baseline = self.execute(arguments, singleton)
                for key in ["tcp4", "tcp6", "udp4", "udp6", "unix", "dns_service", "resolver",
                            "singleton_bind", "other_bind", "other_connect"]:
                    self.assertEqual(baseline[key], 0, (key, baseline))
                self.assertEqual(baseline["direct_fork"], 0)
                self.assertEqual(baseline["direct_spawn"], 0)
                for listener in listeners[:2]:
                    connection, _ = listener.accept()
                    connection.close()
                for listener in listeners[2:]:
                    self.assertEqual(listener.recv(32), b"cm-probe")
                connection, _ = neighbor.accept()
                connection.close()
                restricted = self.execute([str(launcher), *arguments], singleton)
                for key in ["tcp4", "tcp6", "udp4", "udp6"]:
                    self.assertEqual(restricted[key], 1, (key, restricted))
                self.assertEqual(restricted["unix"], 0)
                self.assertEqual(restricted["inherited_unix"], 0)
                self.assertEqual(restricted["singleton_bind"], 0)
                self.assertEqual(restricted["other_bind"], 1)
                self.assertEqual(restricted["other_connect"], 1)
                self.assertEqual(restricted["direct_fork"], 1)
                self.assertEqual(restricted["direct_spawn"], 1)
                self.assertNotEqual(restricted["dns_service"], 0)
                self.assertNotEqual(restricted["resolver"], 0)
                self.assertEqual(baseline["sandboxed"], 0)
                self.assertEqual(baseline["network_denied"], 0)
                self.assertEqual(restricted["sandboxed"], 1)
                self.assertEqual(restricted["network_denied"], 1)
                self.assertEqual(restricted["file_write_denied"], 0)
                self.assertEqual(restricted["file_write_errno"], 0)
                for listener in listeners:
                    with self.assertRaises(socket.timeout):
                        if listener.type == socket.SOCK_STREAM:
                            listener.accept()
                        else:
                            listener.recv(32)
                with self.assertRaises(socket.timeout):
                    neighbor.accept()
                invalid = [None, str(root), str(singleton) + '/']
                for value in invalid:
                    environment = dict(os.environ)
                    environment.pop('CM_CHROMIUM_SINGLETON_DIR', None)
                    if value is not None:
                        environment['CM_CHROMIUM_SINGLETON_DIR'] = value
                    result = subprocess.run([str(launcher), *arguments, '-1'], env=environment,
                                            capture_output=True, timeout=5)
                    self.assertEqual(result.returncode, 65)
                singleton.chmod(0o755)
                try:
                    result = subprocess.run([str(launcher), *arguments, '-1'],
                                            env=dict(os.environ, CM_CHROMIUM_SINGLETON_DIR=str(singleton)),
                                            capture_output=True, timeout=5)
                    self.assertEqual(result.returncode, 65)
                finally:
                    singleton.chmod(0o700)
                print(json.dumps({"baseline": baseline, "restricted": restricted,
                                  "no_packets_after_restriction": True}))
            finally:
                for listener in listeners:
                    listener.close()
                neighbor.close()
                shutil.rmtree(singleton)


if __name__ == "__main__":
    unittest.main()
