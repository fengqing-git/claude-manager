import base64
import hashlib
import http.server
import json
import socket
import struct
import sys
import threading


def service_worker(nonce):
    encoded = json.dumps(nonce)
    return """const nonce=NONCE,boot=crypto.randomUUID(),held=new Map();
self.addEventListener('install',e=>e.waitUntil(self.skipWaiting()));
self.addEventListener('activate',e=>e.waitUntil(clients.claim()));
self.addEventListener('fetch',e=>{
 const path=new URL(e.request.url).pathname;
 if(path.endsWith('/worker-boot'))e.respondWith(Promise.resolve(new Response(boot)));
 if(path.endsWith('/fresh'))e.respondWith(Promise.resolve(new Response('fresh:'+nonce)));
 if(path.endsWith('/offline'))e.respondWith(Promise.resolve(new Response('<!doctype html><body data-fixture="'+nonce+'">'+nonce+'</body>',{headers:{'Content-Type':'text/html'}})));
 for(const kind of ['synthetic','stream'])if(path.endsWith('/held-'+kind))e.respondWith(new Promise(resolve=>{
   held.set(kind,resolve);clients.matchAll().then(all=>all.forEach(c=>c.postMessage('held:'+kind+':'+nonce)));
 }));
});
self.addEventListener('message',e=>{if(e.data!=='release:'+nonce)return;
 for(const [kind,resolve] of held){const value='old:'+nonce;
   resolve(new Response(kind==='stream'?new ReadableStream({start(c){c.enqueue(new TextEncoder().encode(value));c.close();}}):value));
 }held.clear();
});""".replace("NONCE", encoded)


class FixtureServer(http.server.ThreadingHTTPServer):
    daemon_threads = True
    allow_reuse_address = False

    def __init__(self, port, nonce):
        self.nonce = nonce
        self.offline = False
        self.hits = {}
        self.connections = 0
        self.errors = {}
        self.fatal = None
        self.guard = threading.Lock()
        super().__init__(("127.0.0.1", port), Handler)
        self.worker = threading.Thread(target=self.serve_forever, daemon=True)
        self.worker.start()

    def get_request(self):
        stream, address = super().get_request()
        with self.guard:
            self.connections += 1
        return stream, address

    def handle_error(self, _request, _address):
        error = sys.exc_info()[1]
        name = type(error).__name__
        with self.guard:
            self.errors[name] = self.errors.get(name, 0) + 1
            if not isinstance(error, (BrokenPipeError, ConnectionResetError, ConnectionAbortedError, TimeoutError)):
                self.fatal = name

    def snapshot(self):
        with self.guard:
            return {"nonce": self.nonce, "bind": self.server_address[0],
                    "port": self.server_address[1], "connections": self.connections,
                    "hits": dict(self.hits), "errors": dict(self.errors), "fatal": self.fatal}

    def close(self):
        self.shutdown()
        self.server_close()
        self.worker.join(timeout=5)
        if self.worker.is_alive():
            raise RuntimeError("server shutdown timed out")


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_args):
        pass

    def handle_one_request(self):
        self.connection.settimeout(180)
        super().handle_one_request()

    def do_POST(self):
        self.reply(405, b"")

    def do_GET(self):
        prefix = "/" + self.server.nonce + "/"
        if len(self.path) > 512 or not self.path.startswith(prefix):
            self.reply(404, b"")
            return
        route = self.path[len(prefix):].split("?", 1)[0]
        with self.server.guard:
            if len(self.server.hits) >= 1024:
                self.reply(503, b"")
                return
            self.server.hits[route] = self.server.hits.get(route, 0) + 1
        if self.server.offline:
            self.close_connection = True
            return
        if route == "socket":
            self.websocket()
        elif route == "asset":
            self.reply(200, self.server.nonce.encode())
        elif route == "body-large":
            nonce = self.server.nonce.encode()
            self.reply(200, nonce + b"x" * (8 * 1024 * 1024 - len(nonce) * 2) + nonce,
                       "application/octet-stream", "max-age=3600")
        elif route == "sw.js":
            self.reply(200, service_worker(self.server.nonce).encode(), "text/javascript")
        elif route == "manifest.webmanifest":
            self.reply(200, json.dumps({"name": self.server.nonce, "start_url": prefix,
                                       "display": "standalone"}).encode(), "application/manifest+json")
        else:
            nonce = self.server.nonce
            body = ('<!doctype html><meta charset="utf-8"><link rel="manifest" href="' + prefix +
                    'manifest.webmanifest"><title>' + nonce + '</title><body data-fixture="' +
                    nonce + '">' + nonce + '</body>')
            self.reply(200, body.encode(), "text/html")

    def reply(self, status, body, content="text/plain", cache="no-store"):
        self.send_response(status)
        self.send_header("Content-Type", content)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", cache)
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(body)
        self.close_connection = True

    def websocket(self):
        key = self.headers.get("Sec-WebSocket-Key", "")
        if self.headers.get("Upgrade", "").lower() != "websocket" or len(key) > 128:
            self.reply(400, b"")
            return
        try:
            if len(base64.b64decode(key, validate=True)) != 16:
                raise ValueError("invalid key")
        except ValueError:
            self.reply(400, b"")
            return
        accept = base64.b64encode(hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()).decode()
        self.send_response(101)
        self.send_header("Upgrade", "websocket")
        self.send_header("Connection", "Upgrade")
        self.send_header("Sec-WebSocket-Accept", accept)
        self.end_headers()
        for _ in range(256):
            head = self.rfile.read(2)
            if not head or head[0] == 0x88:
                break
            if len(head) != 2 or head[0] != 0x81 or head[1] & 0x80 == 0:
                raise ValueError("unsupported fixture frame")
            size = head[1] & 0x7f
            if size > 125:
                raise ValueError("fixture frame too large")
            mask = self.rfile.read(4)
            data = self.rfile.read(size)
            if len(mask) != 4 or len(data) != size:
                raise ValueError("truncated fixture frame")
            message = bytes(value ^ mask[index % 4] for index, value in enumerate(data))
            if message.decode() != self.server.nonce:
                raise ValueError("foreign fixture nonce")
            self.wfile.write(struct.pack("BB", 0x81, len(message)) + message)
            self.wfile.flush()
        self.close_connection = True
