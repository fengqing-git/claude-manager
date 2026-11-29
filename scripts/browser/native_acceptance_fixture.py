"""Private control channel and narrowly scoped proxy for native acceptance."""

from __future__ import annotations

from http.server import ThreadingHTTPServer
import json
import secrets
import socketserver
import struct
import threading
import time
from urllib.parse import urlsplit

from controlled_proxy import receive
from fixture import Handler as PageHandler
from native_acceptance_evidence import Evidence, account_id, phase_id, no_canary_packets, positive_canary
from native_acceptance_proxy import (
    AcceptanceProxy as AcceptanceProxy,
    VerifiedDns as VerifiedDns,
    dns_policy_reply as dns_policy_reply,
)
from turn_server import TurnCanary

MAX_REQUEST = 16 * 1024 * 1024


class AcceptanceFixture:
    def __init__(self, output):
        self.output = output
        self.finished = threading.Event()
        self.lock = threading.Lock()
        self.requests = []
        self.finished_successfully = False
        self.resources = []
        self.errors = []
        self.canary_checks = 0
        self.proxies = {}
        self.account_proxies = {}
        self.pending_routes = {}
        self.proxy_switched = False
        self.verified_dns = VerifiedDns()

    def start(self):
        fixture = self

        class Handler(PageHandler):
            def do_GET(self):
                parsed = urlsplit(self.path)
                with fixture.lock:
                    if len(fixture.requests) >= 4096:
                        self.send_error(503)
                        return
                    fixture.requests.append({"path": self.path, "at": time.monotonic()})
                if parsed.path.startswith("/gate/fresh/") and len(self.path) <= 128:
                    token = parsed.path.rsplit("/", 1)[1]
                    if not token or len(token) > 64 or not token.isalnum():
                        self.send_error(400)
                        return
                    body = token.encode("ascii")
                    self.send_response(200)
                    self.send_header("Cache-Control", "no-store, max-age=0")
                    self.send_header("Content-Length", str(len(body)))
                    self.end_headers()
                    self.wfile.write(body)
                else:
                    super().do_GET()

        self.http = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.http.daemon_threads = True
        self.http_thread = threading.Thread(target=self.http.serve_forever, daemon=True)
        self.http_thread.start()
        self.local_origin = "http://127.0.0.1:" + str(self.http.server_port)
        self.origin = "https://example.com"
        self.evidence = Evidence(self.output, self.origin)
        self.proxy = AcceptanceProxy(self.http.server_port, self.verified_dns).__enter__()
        self.proxies["legacy"] = self.proxy
        positive = TurnCanary().__enter__()
        try:
            self.positive = positive_canary(positive)
        except BaseException:
            self.evidence.save("canary-host-positive-failed.json", positive.snapshot())
            raise
        finally:
            positive.close()
        self.positive["cleanup"] = positive.snapshot()
        self.evidence.save("canary-host-positive.json", self.positive)
        self.canary = TurnCanary().__enter__()

        class Server(socketserver.ThreadingMixIn, socketserver.UnixStreamServer):
            daemon_threads = False
            block_on_close = True

        class Control(socketserver.BaseRequestHandler):
            def handle(self):
                self.request.settimeout(30)
                try:
                    size = struct.unpack(">I", receive(self.request, 4))[0]
                    if not 0 < size <= MAX_REQUEST:
                        raise ValueError("Bounded private control request required")
                    request = json.loads(receive(self.request, size))
                    value = {"ok": True, "result": fixture.dispatch(request)}
                except Exception as error:
                    fixture.errors.append(type(error).__name__)
                    value = {"ok": False, "error": {"type": type(error).__name__, "message": str(error)[:200]}}
                data = json.dumps(value, separators=(",", ":")).encode()
                if len(data) > 1024 * 1024:
                    raise ValueError("Bounded private control response required")
                self.request.sendall(struct.pack(">I", len(data)) + data)

        self.control = self.output / "control.sock"
        self.server = Server(str(self.control), Control)
        self.control.chmod(0o600)
        self.server_thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.server_thread.start()
        return self

    def snapshot(self, account=None):
        with self.lock:
            requests = list(self.requests)
            proxies = dict(self.proxies)
            accounts = dict(self.account_proxies)
            if account is not None and account not in accounts:
                raise ValueError("Unknown proxy account")
            active = self.account_proxies.get(account, "legacy")
        return {"proxy": proxies[active].snapshot(),
                "proxies": {name: proxy.snapshot() for name, proxy in proxies.items()},
                "account_proxies": accounts, "proxy_endpoints": {name: proxy.port for name, proxy in proxies.items()},
                "shared_verified_dns": self.verified_dns.snapshot(),
                "origin_requests": requests,
                "canary": self.canary.snapshot(), "control_errors": list(self.errors)}

    def allocate_proxy(self, account, replace):
        account = account_id(account)
        with self.lock:
            current = self.account_proxies.get(account)
            if replace and (current is None or self.proxy_switched):
                raise ValueError("Only one existing account may receive a replacement proxy")
            if current is None and len(self.account_proxies) >= 3:
                raise ValueError("Exactly three dedicated proxy accounts are allowed")
            if current is None or replace:
                proxy = AcceptanceProxy(self.http.server_port, self.verified_dns)
                if any(proxy.port == other.port or proxy.username == other.username or proxy.password == other.password
                       for other in self.proxies.values()):
                    proxy.server.server_close()
                    raise ValueError("The new proxy did not receive unique credentials and endpoint")
                try:
                    proxy.__enter__()
                except BaseException:
                    proxy.server.server_close()
                    raise
                current = f"endpoint-{len(self.proxies)}"
                self.proxies[current] = proxy
                self.account_proxies[account] = current
                self.proxy_switched |= replace
            proxy = self.proxies[current]
        return {"endpoint": current, "port": proxy.port,
                "username": proxy.username.decode(), "password": proxy.password.decode()}

    def traffic(self):
        with self.lock:
            proxies = dict(self.proxies)
        result = {}
        for name, proxy in proxies.items():
            value = proxy.snapshot()
            result[name] = {"dns_queries": value["dns_queries"], "tcp_443_streams": value["tcp_443_streams"],
                            "upstream_bytes": sum(row["upstream_bytes"] for row in value["tunnels"]),
                            "downstream_bytes": sum(row["downstream_bytes"] for row in value["tunnels"])}
        return result

    def begin_route(self, request):
        account, phase = account_id(request["account"]), phase_id(request["phase"])
        step = request["step"]
        if step not in {"initial", "switched", "disabled", "restored"}:
            raise ValueError("Unknown proxy routing step")
        with self.lock:
            endpoint = self.account_proxies.get(account)
            if endpoint is None or len(self.pending_routes) >= 8:
                raise ValueError("A bounded assigned account proxy is required")
        before = self.traffic()
        deadline = time.monotonic() + 2
        while time.monotonic() < deadline:
            time.sleep(0.05)
            after = self.traffic()
            if all(value == after.get(name) for name, value in before.items() if name != endpoint or step == "disabled"):
                before = after
                break
            before = after
        else:
            raise ValueError("Unrelated proxy traffic did not settle before the routing check")
        token = secrets.token_hex(16)
        with self.lock:
            if len(self.pending_routes) >= 8 or token in self.pending_routes or self.account_proxies.get(account) != endpoint:
                raise ValueError("The bounded routing scope changed during preparation")
            self.pending_routes[token] = {"account": account, "phase": phase, "step": step,
                                          "endpoint": endpoint, "before": before}
        return {"token": token, "endpoint": endpoint}

    def finish_route(self, request):
        token = request["token"]
        if not isinstance(token, str) or len(token) != 32 or any(value not in "0123456789abcdef" for value in token):
            raise ValueError("A bounded routing token is required")
        with self.lock:
            pending = self.pending_routes.pop(token, None)
            if pending is None or self.account_proxies[pending["account"]] != pending["endpoint"]:
                raise ValueError("Routing scope disappeared or changed during observation")
        return self.evidence.route({**pending, "after": self.traffic(), "fetch": request["fetch"]})

    def dispatch(self, request):
        if not isinstance(request, dict) or type(request.get("v")) is not int or request["v"] != 1:
            raise ValueError("Versioned private fixture request required")
        operation = request.get("op")
        if operation == "probe":
            return self.evidence.probe(request)
        if operation == "history":
            return self.evidence.history(request)
        if operation == "observation":
            return self.evidence.observation(request)
        if operation == "account_proxy":
            if set(request) != {"v", "op", "account", "replace"} or type(request["replace"]) is not bool:
                raise ValueError("An explicit account proxy assignment is required")
            return self.allocate_proxy(request["account"], request["replace"])
        if operation == "route_begin":
            if set(request) != {"v", "op", "account", "phase", "step"}:
                raise ValueError("An exact account routing scope is required")
            return self.begin_route(request)
        if operation == "route_finish":
            if set(request) != {"v", "op", "token", "fetch"}:
                raise ValueError("An exact completed routing scope is required")
            return self.finish_route(request)
        if operation == "proxy":
            if set(request) - {"v", "op", "account", "enabled"} or type(request.get("enabled")) is not bool:
                raise ValueError("An explicit proxy state is required")
            account = account_id(request["account"]) if "account" in request else None
            if account is not None and account not in self.account_proxies:
                raise ValueError("Unknown proxy account")
            self.proxies[self.account_proxies.get(account, "legacy")].set_enabled(request["enabled"])
            return self.snapshot(account)
        if operation == "snapshot":
            if set(request) - {"v", "op", "account"}:
                raise ValueError("Unexpected snapshot fields")
            account = account_id(request["account"]) if "account" in request else None
            return self.snapshot(account)
        if operation == "canary":
            with self.lock:
                self.canary_checks += 1
                number = self.canary_checks
            if number > 128:
                raise ValueError("Canary observation bound exceeded")
            self.evidence.save(f"canary-observation-{number:03}.json", self.canary.snapshot())
            return no_canary_packets(self.canary)
        if operation == "finish":
            if set(request) - {"v", "op", "require_proxy_routes"} or type(request.get("require_proxy_routes", False)) is not bool:
                raise ValueError("Invalid final proxy verification request")
            result = self.evidence.final()
            if request.get("require_proxy_routes") is True:
                if self.pending_routes:
                    raise ValueError("Unfinished proxy routing observations remain")
                result.update(self.evidence.routing_final(self.account_proxies))
            result["canary"] = no_canary_packets(self.canary)
            self.finished_successfully = True
            self.finished.set()
            return result
        raise ValueError("Unknown private fixture operation")

    def close(self):
        for name in ("server", "http"):
            server = getattr(self, name, None)
            if server is not None:
                server.shutdown()
                server.server_close()
        for name in ("server_thread", "http_thread"):
            thread = getattr(self, name, None)
            if thread is not None:
                thread.join(timeout=5)
        if hasattr(self, "canary"):
            self.canary.close()
        for proxy in self.proxies.values():
            proxy.__exit__(None, None, None)
        if hasattr(self, "evidence") and hasattr(self, "canary"):
            value = self.snapshot()
            value.update({"completed": self.finished_successfully, "production_accounts_touched": False,
                          "full_packet_containment_verified": False, "claude_login_verified": False})
            self.evidence.save("fixture-final.json", value)
