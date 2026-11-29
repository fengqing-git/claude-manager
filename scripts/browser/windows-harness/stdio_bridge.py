"""Bounded private relay between one overlapped endpoint and Rust's sync stdio."""

import struct
import threading

MAX_FRAME = 65536


def write_exact(stream, data):
    offset = 0
    while offset < len(data):
        count = stream.write(data[offset:])
        if count is None or count <= 0:
            raise OSError("Owned Rust stdio write was incomplete")
        offset += count


def read_exact(stream, count):
    result = bytearray()
    while len(result) < count:
        block = stream.read(count - len(result))
        if not block:
            if not result:
                return None
            raise EOFError("Partial owned stdio frame")
        result.extend(block)
    return bytes(result)


class StdioBridge:
    def __init__(self, endpoint, process):
        if process.stdin is None or process.stdout is None:
            raise ValueError("A privately owned process with synchronous pipes is required")
        self.endpoint, self.process = endpoint, process
        self.report = {"requests": 0, "responses": 0, "error_types": [], "threads_stopped": False,
                       "public_tcp_listener": False, "real_core_used": False}
        self.threads = [threading.Thread(target=method, daemon=True) for method in (self._input, self._output)]

    def start(self):
        for thread in self.threads:
            thread.start()
        return self

    def _io_error(self, error):
        code = getattr(error, "code", None) or getattr(error, "winerror", None) or error.errno
        if code not in {109, 232, 233, 995}:
            self.report["error_types"].append(type(error).__name__)

    def _input(self):
        try:
            while True:
                prefix = self.endpoint.read_exact(4, None)
                length = struct.unpack(">I", prefix)[0]
                if not 0 < length <= MAX_FRAME:
                    raise ValueError("Bounded Core-to-Rust frame required")
                body = self.endpoint.read_exact(length, 10)
                write_exact(self.process.stdin, prefix + body)
                self.process.stdin.flush()
                self.report["requests"] += 1
        except OSError as error:
            self._io_error(error)
        except Exception as error:
            self.report["error_types"].append(type(error).__name__)
        finally:
            self.process.stdin.close()

    def _output(self):
        try:
            while True:
                prefix = read_exact(self.process.stdout, 4)
                if prefix is None:
                    break
                length = struct.unpack(">I", prefix)[0]
                if not 0 < length <= MAX_FRAME:
                    raise ValueError("Bounded Rust-to-Core frame required")
                body = read_exact(self.process.stdout, length)
                if body is None:
                    raise EOFError("Missing owned Rust response")
                self.endpoint.write_all(prefix, 5)
                self.endpoint.write_all(body, 5)
                self.report["responses"] += 1
        except OSError as error:
            self._io_error(error)
        except Exception as error:
            self.report["error_types"].append(type(error).__name__)
        finally:
            self.endpoint.close()

    def close(self):
        self.endpoint.close()
        for thread in self.threads:
            thread.join(timeout=10)
        self.report["threads_stopped"] = not any(thread.is_alive() for thread in self.threads)
        if not self.report["threads_stopped"] or self.report["error_types"]:
            raise RuntimeError("Owned private stdio relay did not drain")
