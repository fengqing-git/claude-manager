"""A loopback-only diagnostic origin with a bounded, fixed response."""

from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import threading

BODY = (b"<!doctype html><meta charset=utf-8><title>Dedicated browser test</title>"
        b"<style>body{font:20px system-ui;padding:48px;background:#f6f7fb;color:#18263b}"
        b"h1{font-size:32px}p{max-width:560px;line-height:1.7}</style>"
        b"<h1>Dedicated browser test</h1>"
        b"<p>This temporary window checks native tabs, profile storage, history, "
        b"and renderer sandbox status. It contains no account credentials.</p>")

SAMPLE = Path(__file__).with_name("sample.js").read_text()
SERVICE_WORKER = ("const sample = " + SAMPLE + ";\n" +
    "self.addEventListener('install', event => event.waitUntil(self.skipWaiting()));\n" +
    "self.addEventListener('activate', event => event.waitUntil(self.clients.claim()));\n" +
    "self.addEventListener('message', event => {\n" +
    " if (event.data.op !== 'sample' || event.ports.length !== 1) return;\n" +
    " event.waitUntil(sample().then(value => event.ports[0].postMessage({value}),\n" +
    " () => event.ports[0].postMessage({error:true})));\n" +
    "});\n").encode()


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        if len(self.path) > 128 or not self.path.startswith("/gate/"):
            self.send_error(404)
            return
        self.send_response(200)
        script = self.path == "/gate/service-worker.js"
        body = SERVICE_WORKER if script else BODY
        self.send_header("Content-Type", "application/javascript" if script else "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


@contextmanager
def origin():
    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    server.daemon_threads = True
    server.timeout = 2
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        yield "http://127.0.0.1:" + str(server.server_port)
    finally:
        server.shutdown()
        server.server_close()
        thread.join(timeout=3)
