"""A loopback-only fixed Anthropic API response, never an external model."""

import base64
import http.server
import json
import threading
import urllib.parse

from image_png import fingerprint

DUMMY_KEY = "cm-image-fixture-local-only"
ANSWER = "CM_IMAGE_FIXTURE_OK"


def images(value, depth=0):
    if depth > 64:
        raise ValueError("fixture JSON is too deep")
    found = []
    if isinstance(value, dict):
        if value.get("type") == "image":
            source = value.get("source", {})
            if source.get("type") != "base64" or source.get("media_type") != "image/png":
                raise ValueError("fixture expects a base64 PNG, not a textual path")
            encoded = source.get("data")
            if not isinstance(encoded, str) or len(encoded) > 12 * 1024 * 1024:
                raise ValueError("fixture image exceeds its limit")
            found.append(fingerprint(base64.b64decode(encoded, validate=True)))
        else:
            for child in value.values():
                found.extend(images(child, depth + 1))
    elif isinstance(value, list):
        for child in value:
            found.extend(images(child, depth + 1))
    return found


class FixtureApi:
    def __init__(self):
        self.receipts = []
        self.requests = []
        self.blocked_external = 0
        self.blocked_hosts = []
        self.lock = threading.Lock()
        fixture = self

        class Handler(http.server.BaseHTTPRequestHandler):
            def setup(self):
                super().setup()
                self.connection.settimeout(3)

            def log_message(self, *_args):
                pass

            def response(self, status, body):
                payload = json.dumps(body, separators=(",", ":")).encode()
                self.send_response(status)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(payload)))
                self.end_headers()
                self.wfile.write(payload)

            def route(self):
                target = urllib.parse.urlsplit(self.path)
                if target.hostname not in (None, "127.0.0.1", "localhost"):
                    with fixture.lock:
                        fixture.blocked_external += 1
                    self.response(403, {"error": {"type": "permission_error", "message": "fixture denies external destinations"}})
                    return None
                return target.path

            def do_CONNECT(self):
                host = urllib.parse.urlsplit("http://" + self.path).hostname or "unknown"
                if len(host) > 253 or any(c not in "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.-:" for c in host):
                    host = "invalid"
                with fixture.lock:
                    fixture.blocked_external += 1
                    if len(fixture.blocked_hosts) < 16:
                        fixture.blocked_hosts.append(host)
                self.response(403, {"error": "fixture denies external destinations"})

            def do_GET(self):
                if self.route() is None:
                    return
                self.response(200, {"data": [{"id": "claude-sonnet-4-6", "type": "model", "display_name": "Synthetic fixture", "created_at": "2026-01-01T00:00:00Z"}], "has_more": False})

            def do_POST(self):
                attempt = {"pathKnown": False, "chunked": bool(self.headers.get("Transfer-Encoding")),
                           "contentEncoding": self.headers.get("Content-Encoding", "identity"),
                           "status": "started"}
                with fixture.lock:
                    if len(fixture.requests) < 32:
                        fixture.requests.append(attempt)
                route = self.route()
                attempt["pathKnown"] = bool(route and (route.endswith("/messages") or route.endswith("/count_tokens")))
                if route is None:
                    return
                if self.headers.get("x-api-key") != DUMMY_KEY or self.headers.get("Transfer-Encoding"):
                    attempt["status"] = 403
                    self.response(403, {"error": "fixture authentication rejected"})
                    return
                try:
                    length = int(self.headers.get("Content-Length", "0"))
                    if not 0 < length <= 16 * 1024 * 1024:
                        raise ValueError("invalid fixture body length")
                    attempt["bodyBytes"] = length
                    body = json.loads(self.rfile.read(length))
                    if route.endswith("/count_tokens"):
                        self.response(200, {"input_tokens": 1})
                        return
                    if not route.endswith("/messages"):
                        raise ValueError("unknown fixture endpoint")
                    receipt = {"images": images(body.get("messages", [])), "modelWasSimulated": True}
                except (ValueError, TypeError, KeyError, AttributeError, RecursionError) as error:
                    attempt.update(status=400, errorType=type(error).__name__, reason=str(error)[:160])
                    self.response(400, {"error": {"type": "invalid_request_error", "message": "invalid synthetic image request"}})
                    return
                attempt.update(status=200, imageCount=len(receipt["images"]))
                with fixture.lock:
                    fixture.receipts.append(receipt)
                message = {"id": "msg_cm_image_fixture", "type": "message", "role": "assistant", "model": "claude-sonnet-4-6", "content": [], "stop_reason": None, "stop_sequence": None, "usage": {"input_tokens": 1, "output_tokens": 0}}
                if not body.get("stream"):
                    message.update(content=[{"type": "text", "text": ANSWER}], stop_reason="end_turn")
                    self.response(200, message)
                    return
                frames = [
                    ("message_start", {"type": "message_start", "message": message}),
                    ("content_block_start", {"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
                    ("content_block_delta", {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": ANSWER}}),
                    ("content_block_stop", {"type": "content_block_stop", "index": 0}),
                    ("message_delta", {"type": "message_delta", "delta": {"stop_reason": "end_turn", "stop_sequence": None}, "usage": {"output_tokens": 1}}),
                    ("message_stop", {"type": "message_stop"}),
                ]
                payload = b"".join(("event: " + name + "\ndata: " + json.dumps(value, separators=(",", ":")) + "\n\n").encode() for name, value in frames)
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream")
                self.send_header("Content-Length", str(len(payload)))
                self.end_headers()
                self.wfile.write(payload)

        self.server = http.server.HTTPServer(("127.0.0.1", 0), Handler)
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()

    @property
    def url(self):
        return "http://127.0.0.1:" + str(self.server.server_port)

    def close(self):
        self.server.shutdown()
        self.server.server_close()
        self.thread.join(timeout=5)
