import json
import copy
import io
from pathlib import Path
import sqlite3
import socket
import struct
import tempfile
import threading
import types
import unittest
from unittest import mock
import uuid

import native_acceptance
from native_acceptance_evidence import Evidence, account_id, phase_id, private_path
from native_acceptance_fixture import AcceptanceFixture, AcceptanceProxy, VerifiedDns, dns_policy_reply


class AcceptanceOfflineTests(unittest.TestCase):
    @staticmethod
    def query(host, identifier=7, kind=1):
        return (struct.pack(">6H", identifier, 0x100, 1, 0, 0, 0)
                + b"".join(bytes([len(label)]) + label.encode() for label in host.split("."))
                + b"\0" + struct.pack(">HH", kind, 1))

    @staticmethod
    def dns_proxy():
        proxy = object.__new__(AcceptanceProxy)
        proxy.lock, proxy.streams, proxy.addresses = threading.Lock(), set(), set()
        proxy.verified_dns, proxy.enabled, proxy.generation = VerifiedDns(), True, 0
        proxy.username, proxy.password, proxy.origin_port = b"user", b"password", 12345
        proxy.report = {"dns_queries": 0, "dns_refused": 0, "stage_errors": {}, "tunnels": []}
        return proxy

    @staticmethod
    def counters():
        return {name: {"dns_queries": 0, "tcp_443_streams": 0, "upstream_bytes": 0, "downstream_bytes": 0}
                for name in ("legacy", "endpoint-1", "endpoint-2", "endpoint-3")}

    def test_identity_and_phase_reject_aliases_and_boolean_phases(self):
        account = str(uuid.uuid4())
        self.assertEqual(account_id(account), account)
        for value in (account.upper(), account.replace("-", ""), "../../profile", 1):
            with self.subTest(value=value), self.assertRaises((ValueError, TypeError, AttributeError)):
                account_id(value)
        for value in (True, 0, 4, "1"):
            with self.subTest(value=value), self.assertRaises(ValueError):
                phase_id(value)

    def test_evidence_cannot_escape_or_follow_a_dangling_symlink(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            with self.assertRaises(ValueError):
                private_path(root, root.parent / "outside")
            link = root / "link"
            link.symlink_to(root / "missing")
            with self.assertRaises(ValueError):
                private_path(root, link / "history")

    def test_real_sqlite_query_rejects_foreign_account_history(self):
        with tempfile.TemporaryDirectory() as directory:
            root, account = Path(directory), str(uuid.uuid4())
            owner = uuid.UUID(account).hex
            profile = root / account / "browser/Default"
            profile.mkdir(parents=True)
            origin = "https://example.com"
            with sqlite3.connect(profile / "History") as connection:
                connection.execute("CREATE TABLE urls (url TEXT)")
                connection.executemany("INSERT INTO urls VALUES (?)", [
                    (origin + "/?cm_native=" + owner + suffix,) for suffix in ("-r1", "-r2", "-tab")])
            evidence = Evidence(root, origin)
            result = evidence.history({"account": account, "phase": 2})
            self.assertTrue(result["read_only_sqlite"] and result["isolated"])
            with sqlite3.connect(profile / "History") as connection:
                connection.execute("INSERT INTO urls VALUES (?)", (origin + "/?cm_native=foreign-r1",))
            with self.assertRaises(ValueError):
                evidence.history({"account": account, "phase": 3})

    def test_failed_storage_observation_is_retained_before_rejection(self):
        with tempfile.TemporaryDirectory() as directory:
            root, account = Path(directory), str(uuid.uuid4())
            evidence = Evidence(root, "http://127.0.0.1:11111")
            request = {"account": account, "phase": 1, "storage": {
                "before": {"cookie": "foreign", "local_storage": None}, "after": None, "site_storage": None}}
            with self.assertRaises(ValueError):
                evidence.probe(request)
            self.assertEqual(json.loads((root / f"probe-{account}-1.json").read_text()), request)

    def test_nonempty_history_wal_is_read_instead_of_ignored(self):
        with tempfile.TemporaryDirectory() as directory:
            root, account = Path(directory), str(uuid.uuid4())
            profile = root / account / "browser/Default"
            profile.mkdir(parents=True)
            origin, owner = "https://example.com", uuid.UUID(account).hex
            writer = sqlite3.connect(profile / "History")
            try:
                writer.execute("PRAGMA journal_mode=WAL")
                writer.execute("CREATE TABLE urls (url TEXT)")
                writer.executemany("INSERT INTO urls VALUES (?)", [
                    (origin + "/?cm_native=" + owner + suffix,) for suffix in ("-r1", "-r2", "-tab")])
                writer.commit()
                result = Evidence(root, origin).history({"account": account, "phase": 2})
                self.assertEqual(result["read_mode"], "mode=ro")
                self.assertGreater(result["wal_bytes_before_read"], 0)
                self.assertEqual(len(result["urls"]), 3)
            finally:
                writer.close()

    def test_control_rejects_unknown_operations_without_starting_services(self):
        fixture = AcceptanceFixture(Path("/unused"))
        for request in ({}, {"v": 2, "op": "snapshot"}, {"v": 1, "op": "exec"},
                        {"v": 1, "op": "proxy", "enabled": "yes"}):
            with self.subTest(request=request), self.assertRaises(ValueError):
                fixture.dispatch(request)

    def test_expressions_remain_native_samples_and_bound_storage_markers(self):
        scripts = native_acceptance.expressions({"urls": [], "username": "fixture", "credential": "fixture"})
        self.assertNotIn("__CM_SAMPLE_SOURCE__", scripts["probe_expression"])
        self.assertIn("getImageData", scripts["probe_expression"])
        self.assertIn("OfflineAudioContext", scripts["probe_expression"])
        self.assertIn("__OWNER__", scripts["storage_expression"])
        self.assertIn("__EXPECTED__", scripts["storage_expression"])
        self.assertNotIn("__CM_TURN_CONFIGURATION__", scripts["turn_expression"])

    def test_routing_proof_rejects_cross_endpoint_traffic_and_retains_failure(self):
        with tempfile.TemporaryDirectory() as directory:
            evidence = Evidence(Path(directory), "https://example.com")
            before, after = self.counters(), self.counters()
            after["endpoint-1"].update(dns_queries=1, tcp_443_streams=1, upstream_bytes=50, downstream_bytes=100)
            request = {"account": str(uuid.uuid4()), "phase": 1, "step": "initial", "endpoint": "endpoint-1",
                       "before": before, "after": after, "fetch": {"ok": True, "contains_marker": True, "status": 200}}
            self.assertTrue(evidence.route(request)["verified"])
            leaked = copy.deepcopy(request)
            leaked["after"]["endpoint-2"]["upstream_bytes"] = 1
            with self.assertRaises(ValueError): evidence.route(leaked)
            self.assertTrue((Path(directory) / f"proxy-route-002-{request['account']}-1.json").is_file())

    def test_disabled_route_requires_failure_and_no_successful_endpoint_traffic(self):
        with tempfile.TemporaryDirectory() as directory:
            evidence = Evidence(Path(directory), "https://example.com")
            counters = self.counters()
            request = {"account": str(uuid.uuid4()), "phase": 1, "step": "disabled", "endpoint": "endpoint-1",
                       "before": counters, "after": copy.deepcopy(counters), "fetch": {"ok": False, "error": "TypeError"}}
            self.assertTrue(evidence.route(request)["verified"])
            request["after"]["endpoint-3"]["tcp_443_streams"] = 1
            with self.assertRaises(ValueError): evidence.route(request)

    def test_final_requires_three_distinct_endpoints_and_replacement_fault_recovery(self):
        with tempfile.TemporaryDirectory() as directory:
            evidence = Evidence(Path(directory), "https://example.com")
            accounts = [str(uuid.uuid4()) for _ in range(3)]
            evidence.probes = {(account, 1): {} for account in accounts}
            evidence.routes = [{"account": account, "phase": phase, "step": "initial", "endpoint": f"endpoint-{number}"}
                               for number, account in enumerate(accounts, 1) for phase in (1, 2)]
            for step in ("switched", "disabled", "restored"):
                evidence.routes.append({"account": accounts[0], "phase": 1, "step": step, "endpoint": "endpoint-4"})
            self.assertTrue(evidence.routing_final(accounts)["cross_account_proxy_routing_verified"])
            evidence.routes.pop()
            with self.assertRaises(ValueError): evidence.routing_final(accounts)

    def test_proxy_allocation_is_unique_bounded_and_switches_only_one_account(self):
        class Proxy:
            count = 0
            def __init__(self, _, verified_dns=None):
                Proxy.count += 1
                self.port = 20000 + Proxy.count
                self.username = f"{Proxy.count:032x}".encode()
                self.password = f"{Proxy.count:064x}".encode()
                self.server = types.SimpleNamespace(server_close=lambda: None)
            def __enter__(self): return self
        fixture = AcceptanceFixture(Path("/unused"))
        fixture.http = types.SimpleNamespace(server_port=12345)
        fixture.proxies["legacy"] = Proxy(12345)
        accounts = [str(uuid.uuid4()) for _ in range(3)]
        with mock.patch("native_acceptance_fixture.AcceptanceProxy", Proxy):
            rows = [fixture.allocate_proxy(account, False) for account in accounts]
            for field in ("endpoint", "port", "username", "password"):
                self.assertEqual(len({row[field] for row in rows}), 3)
            self.assertEqual(fixture.allocate_proxy(accounts[0], False), rows[0])
            with self.assertRaises(ValueError): fixture.allocate_proxy(str(uuid.uuid4()), False)
            replaced = fixture.allocate_proxy(accounts[0], True)
            self.assertNotIn(replaced["port"], {row["port"] for row in rows})
            self.assertEqual(fixture.account_proxies[accounts[1]], rows[1]["endpoint"])
            with self.assertRaises(ValueError): fixture.allocate_proxy(accounts[1], True)
            self.assertEqual(len(fixture.proxies), 5)

    def test_other_endpoint_credentials_are_rejected_before_any_connection(self):
        proxy = object.__new__(AcceptanceProxy)
        proxy.username, proxy.password = b"endpoint-b", b"password-b"
        class Stream(io.BytesIO):
            sent = b""
            def recv(self, size): return self.read(size)
            def sendall(self, data): self.sent += data
            def settimeout(self, _): pass
        username, password = b"endpoint-a", b"password-a"
        stream = Stream(b"\x05\x01\x02\x01" + bytes([len(username)]) + username + bytes([len(password)]) + password)
        proxy._serve(stream)
        self.assertEqual(stream.sent, b"\x05\x02\x01\x01")

    def test_replacement_proxy_can_use_only_shared_verified_public_dns(self):
        import struct
        def query(host):
            return struct.pack(">6H", 7, 0x100, 1, 0, 0, 0) + b"".join(bytes([len(label)]) + label.encode()
                for label in host.split(".")) + b"\0\0\1\0\1"
        shared, unrelated = VerifiedDns(), VerifiedDns()
        old, new = object.__new__(AcceptanceProxy), object.__new__(AcceptanceProxy)
        old.verified_dns = new.verified_dns = shared
        self.assertFalse(new.verified_dns.allows("93.184.216.34"))
        old.verified_dns.remember(query("example.com"), {"93.184.216.34"})
        self.assertTrue(new.verified_dns.allows("93.184.216.34"))
        self.assertFalse(unrelated.allows("93.184.216.34"))
        self.assertEqual(shared.snapshot(), {"example.com": ["93.184.216.34"]})
        for host, address in (("unapproved.example", "93.184.216.35"), ("example.com", "127.0.0.1"),
                              ("example.com", "192.0.2.1"), ("example.com", "224.0.0.1")):
            with self.subTest(host=host, address=address), self.assertRaises(ValueError):
                shared.remember(query(host), {address})
        self.assertFalse(shared.allows("93.184.216.35"))
        self.assertEqual(shared.snapshot(), {"example.com": ["93.184.216.34"]})
        with self.assertRaises(ValueError):
            shared.remember(query("example.com"), {f"93.184.0.{number}" for number in range(1, 130)})
        self.assertEqual(shared.snapshot(), {"example.com": ["93.184.216.34"]})

    def test_cached_dns_switch_permits_a_real_socks_handshake_without_sharing_counters(self):
        import socket
        import struct
        shared = VerifiedDns()
        query = struct.pack(">6H", 7, 0x100, 1, 0, 0, 0) + b"\x07example\x03com\0\0\1\0\1"
        proxy = object.__new__(AcceptanceProxy)
        proxy.verified_dns, proxy.lock, proxy.streams = shared, threading.Lock(), set()
        proxy.enabled, proxy.generation, proxy.origin_port = True, 0, 12345
        proxy.username, proxy.password = b"new-endpoint", b"new-password"
        proxy.report = {"rejected": 0, "tcp_443_streams": 0, "dns_queries": 0, "tunnels": []}
        class Stream(io.BytesIO):
            sent = b""
            def recv(self, size): return self.read(size)
            def sendall(self, data): self.sent += data
            def settimeout(self, _): pass
        request = (b"\x05\x01\x02\x01" + bytes([len(proxy.username)]) + proxy.username
                   + bytes([len(proxy.password)]) + proxy.password + b"\x05\x01\x00\x01"
                   + socket.inet_aton("93.184.216.34") + struct.pack(">H", 443))
        before = Stream(request)
        proxy._serve(before)
        self.assertEqual(before.sent[-10:], b"\x05\x02\x00\x01" + b"\0" * 6)
        shared.remember(query, {"93.184.216.34"})
        connected = []
        class Upstream:
            def settimeout(self, _): pass
            def connect(self, address): connected.append(address)
            def close(self): pass
        after = Stream(request)
        with mock.patch("native_acceptance_proxy.socket.socket", return_value=Upstream()), \
             mock.patch("native_acceptance_proxy.select.select", return_value=([after], [], [])):
            proxy._serve(after)
        self.assertEqual(connected, [("93.184.216.34", 443)])
        self.assertEqual(after.sent[-10:], b"\x05\0\0\x01" + b"\0" * 6)
        self.assertEqual(proxy.report["dns_queries"], 0)
        self.assertEqual(proxy.report["tcp_443_streams"], 1)

    def test_routing_control_tokens_are_single_use_and_reject_changed_accounts(self):
        with tempfile.TemporaryDirectory() as directory:
            root, account = Path(directory), str(uuid.uuid4())
            fixture = AcceptanceFixture(root)
            fixture.account_proxies[account] = "endpoint-1"
            fixture.evidence = Evidence(root, "https://example.com")
            traffic = self.counters()
            with mock.patch.object(fixture, "traffic", side_effect=lambda: copy.deepcopy(traffic)), \
                 mock.patch("native_acceptance_fixture.time.sleep"):
                request = {"v": 1, "op": "route_begin", "account": account, "phase": 1, "step": "initial"}
                scope = fixture.dispatch(request)
                traffic["endpoint-1"].update(tcp_443_streams=1, upstream_bytes=20, downstream_bytes=40)
                finish = {"v": 1, "op": "route_finish", "token": scope["token"],
                          "fetch": {"ok": True, "contains_marker": True, "status": 200}}
                self.assertTrue(fixture.dispatch(finish)["verified"])
                with self.assertRaises(ValueError): fixture.dispatch(finish)
                scope = fixture.dispatch(request)
                fixture.account_proxies[account] = "endpoint-2"
                finish["token"] = scope["token"]
                with self.assertRaises(ValueError): fixture.dispatch(finish)

    def test_dns_policy_refuses_unapproved_names_and_types_without_upstream(self):
        self.assertIsNone(dns_policy_reply(self.query("example.com")))
        for query in (self.query("background.invalid"), self.query("example.com", kind=28)):
            response = dns_policy_reply(query)
            self.assertEqual(struct.unpack_from(">6H", response), (7, 0x8185, 1, 0, 0, 0))
            self.assertEqual(response[12:], query[12:])
        with self.assertRaises(ValueError): dns_policy_reply(b"malformed")

    def test_dns_stream_handles_multiple_frames_and_caps_unapproved_questions(self):
        class Stream(io.BytesIO):
            sent = b""
            def recv(self, size): return self.read(size)
            def sendall(self, data): self.sent += data
        queries = [self.query("background.invalid", 1), self.query("example.com", 2),
                   self.query("expired.badssl.com", 3)]
        stream = Stream(b"".join(struct.pack(">H", len(query)) + query for query in queries))
        def exchange(query):
            identifier = struct.unpack_from(">H", query)[0]
            answer = b"\xc0\x0c" + struct.pack(">HHIH", 1, 1, 60, 4) + socket.inet_aton("93.184.216.34")
            return struct.pack(">6H", identifier, 0x8180, 1, 1, 0, 0) + query[12:] + answer, {"93.184.216.34"}
        proxy = self.dns_proxy()
        with mock.patch("native_acceptance_proxy.exchange", side_effect=exchange) as upstream:
            proxy._serve_dns(stream, ["dns_request"], 0)
        self.assertEqual(upstream.call_count, 2)
        output, replies = io.BytesIO(stream.sent), []
        while header := output.read(2):
            replies.append(output.read(struct.unpack(">H", header)[0]))
        self.assertEqual([struct.unpack_from(">H", reply)[0] for reply in replies], [1, 2, 3])
        self.assertEqual([reply[3] & 15 for reply in replies], [5, 0, 0])
        self.assertEqual((proxy.report["dns_queries"], proxy.report["dns_refused"]), (2, 1))
        query = self.query("background.invalid")
        stream = Stream((struct.pack(">H", len(query)) + query) * 100)
        proxy = self.dns_proxy()
        with mock.patch("native_acceptance_proxy.exchange") as upstream:
            proxy._serve_dns(stream, ["dns_request"], 0)
            upstream.assert_not_called()
        self.assertEqual(proxy.report["dns_refused"], 64)
        self.assertTrue(stream.read())

    def test_error_stage_counters_distinguish_dns_timeout_and_broken_pipe_without_messages(self):
        proxy = self.dns_proxy()
        query = self.query("example.com")
        data = (b"\x05\x01\x02\x01\x04user\x08password\x05\x01\0\x01"
                + socket.inet_aton("8.8.8.8") + struct.pack(">H", 53) + struct.pack(">H", len(query)) + query)
        class Stream(io.BytesIO):
            writes = 0
            def recv(self, size): return self.read(size)
            def settimeout(self, _): pass
            def sendall(self, _):
                self.writes += 1
                if self.writes == 4: raise BrokenPipeError(32, "PRIVATE-MARKER")
        with mock.patch("native_acceptance_proxy.exchange", side_effect=TimeoutError("PRIVATE-MARKER")):
            with self.assertRaises(TimeoutError): proxy._serve(Stream(data))
        with mock.patch("native_acceptance_proxy.exchange", return_value=(query, {"93.184.216.34"})):
            with self.assertRaises(BrokenPipeError): proxy._serve(Stream(data))
        self.assertEqual(proxy.report["stage_errors"], {"dns_exchange|TimeoutError|None": 1, "dns_response|BrokenPipeError|32": 1})
        self.assertNotIn("PRIVATE-MARKER", json.dumps(proxy.report))


if __name__ == "__main__":
    unittest.main()
