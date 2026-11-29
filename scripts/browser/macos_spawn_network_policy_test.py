#!/usr/bin/env python3
"""Measure real Seatbelt socket decisions against owned loopback listeners."""

import argparse
import hashlib
import json
import os
import signal
import socket
import subprocess
import sys
import tempfile
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
POLICY = ROOT / "target/browser-engine/macos-arm64/src/sandbox/mac/cm_network_policy.h"
EVIDENCE = ROOT / "target/browser-engine/macos-arm64/native-build"
BASE = """(version 1)
(allow default)
(allow network-outbound (remote tcp) (remote udp))
(allow network-bind network-inbound (local tcp) (local udp))
"""
LEGACY = """(deny network-inbound)
(deny network-outbound)
"""
FILTERED = """(deny network-bind)
(deny network-outbound (remote tcp) (remote udp))
(deny network-bind network-inbound (local tcp) (local udp))
"""
DOMAIN = """(deny system-socket (socket-domain AF_INET) (socket-domain AF_INET6))
"""
SINGLETON = """(allow network-bind network-inbound
 (local unix-socket (literal (param "CM_SINGLETON_SOCKET"))))
"""
PROBE = r'''
#include <arpa/inet.h>
#include <cerrno>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fstream>
#include <string>
#include <sandbox.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>
#include "__CORE_POLICY__"

extern "C" int sandbox_check(pid_t, const char*, int, ...);
extern "C" int sandbox_init_with_parameters(const char*, uint64_t,
                                            const char* const[], char**);

struct Outcome { int socket_error; int operation_error; };

socklen_t Address(int family, int port, sockaddr_storage* storage) {
  std::memset(storage, 0, sizeof(*storage));
  if (family == AF_INET) {
    auto* value = reinterpret_cast<sockaddr_in*>(storage);
    value->sin_family = AF_INET;
    value->sin_port = htons(port);
    value->sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    return sizeof(*value);
  }
  auto* value = reinterpret_cast<sockaddr_in6*>(storage);
  value->sin6_family = AF_INET6;
  value->sin6_port = htons(port);
  value->sin6_addr = in6addr_loopback;
  return sizeof(*value);
}

Outcome Network(int family, int type, int port, bool bind_only,
                bool connected) {
  const int descriptor = socket(family, type, 0);
  if (descriptor < 0) return {errno, -1};
  sockaddr_storage address;
  const socklen_t length = Address(family, bind_only ? 0 : port, &address);
  int error = 0;
  if (bind_only) {
    if (bind(descriptor, reinterpret_cast<sockaddr*>(&address), length))
      error = errno;
  } else if (type == SOCK_STREAM || connected) {
    if (connect(descriptor, reinterpret_cast<sockaddr*>(&address), length))
      error = errno;
    else if (send(descriptor, "x", 1, 0) < 0)
      error = errno;
  } else if (sendto(descriptor, "x", 1, 0,
                    reinterpret_cast<sockaddr*>(&address), length) < 0) {
    error = errno;
  }
  close(descriptor);
  return {0, error};
}

Outcome UnixBind(const char* path) {
  const int descriptor = socket(AF_UNIX, SOCK_STREAM, 0);
  if (descriptor < 0) return {errno, -1};
  sockaddr_un address{};
  address.sun_family = AF_UNIX;
  if (std::strlen(path) >= sizeof(address.sun_path)) {
    close(descriptor);
    return {0, EINVAL};
  }
  std::memcpy(address.sun_path, path, std::strlen(path) + 1);
  const int result = bind(descriptor, reinterpret_cast<sockaddr*>(&address),
                          sizeof(address));
  const int error = result < 0 ? errno : 0;
  close(descriptor);
  return {0, error};
}

void Print(const char* name, Outcome value) {
  printf("\"%s\":{\"socket\":%d,\"operation\":%d},", name,
         value.socket_error, value.operation_error);
}

int main(int argc, char** argv) {
  if (argc != 9) return 90;
  std::ifstream input(argv[1]);
  std::string policy((std::istreambuf_iterator<char>(input)), {});
  if (std::string(argv[2]) == "active") {
    policy += sandbox::kCmNetworkDeny;
    policy += sandbox::kCmProcessDeny;
  } else if (std::string(argv[2]) == "only") {
    policy = sandbox::kCmNetworkOnly;
  }
  const char* parameters[] = {"CM_SINGLETON_SOCKET", argv[8], nullptr};
  char* error = nullptr;
  if (sandbox_init_with_parameters(policy.c_str(), 0, parameters, &error)) {
    fprintf(stderr, "sandbox_init: %s\n", error ? error : "unknown");
    sandbox_free_error(error);
    return 91;
  }
  printf("{");
  Print("tcp4", Network(AF_INET, SOCK_STREAM, atoi(argv[4]), false, true));
  Print("tcp6", Network(AF_INET6, SOCK_STREAM, atoi(argv[5]), false, true));
  Print("udp4_sendto", Network(AF_INET, SOCK_DGRAM, atoi(argv[6]), false, false));
  Print("udp6_sendto", Network(AF_INET6, SOCK_DGRAM, atoi(argv[7]), false, false));
  Print("udp4_connected", Network(AF_INET, SOCK_DGRAM, atoi(argv[6]), false, true));
  Print("udp6_connected", Network(AF_INET6, SOCK_DGRAM, atoi(argv[7]), false, true));
  Print("bind_tcp4", Network(AF_INET, SOCK_STREAM, 0, true, false));
  Print("bind_tcp6", Network(AF_INET6, SOCK_STREAM, 0, true, false));
  Print("bind_udp4", Network(AF_INET, SOCK_DGRAM, 0, true, false));
  Print("bind_udp6", Network(AF_INET6, SOCK_DGRAM, 0, true, false));
  Print("unix_bind", UnixBind(argv[8]));
  int pair[2];
  const int pair_error = socketpair(AF_UNIX, SOCK_STREAM, 0, pair) < 0 ? errno : 0;
  if (!pair_error) { close(pair[0]); close(pair[1]); }
  const ssize_t ipc = write(atoi(argv[3]), "ok", 2);
  printf("\"unix_pair_errno\":%d,\"inherited_ipc_bytes\":%ld,"
         "\"unfiltered_outbound_check\":%d}\n", pair_error, ipc,
         sandbox_check(getpid(), "network-outbound", 0));
}
'''


def drain(listener, stream):
    count = 0
    while True:
        try:
            if stream:
                connection, _ = listener.accept()
                connection.close()
            else:
                listener.recvfrom(65536)
        except BlockingIOError:
            return count
        count += 1


def run(binary, directory, name, policy, mode):
    listeners = []
    receive, send = socket.socketpair()
    try:
        for family, kind in [(socket.AF_INET, socket.SOCK_STREAM),
                             (socket.AF_INET6, socket.SOCK_STREAM),
                             (socket.AF_INET, socket.SOCK_DGRAM),
                             (socket.AF_INET6, socket.SOCK_DGRAM)]:
            listener = socket.socket(family, kind)
            if family == socket.AF_INET6:
                listener.setsockopt(socket.IPPROTO_IPV6, socket.IPV6_V6ONLY, 1)
            listener.bind(("127.0.0.1" if family == socket.AF_INET else "::1", 0))
            if kind == socket.SOCK_STREAM:
                listener.listen(4)
            listener.setblocking(False)
            listeners.append(listener)
        path = directory / (name + ".sb")
        path.write_text(policy)
        argv = [str(binary), str(path), mode, str(send.fileno())]
        argv.extend(str(item.getsockname()[1]) for item in listeners)
        argv.append(str(directory / (name + ".sock")))
        child = subprocess.Popen(argv, pass_fds=(send.fileno(),),
                                 stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                 text=True, start_new_session=True)
        try:
            stdout, stderr = child.communicate(timeout=10)
        except subprocess.TimeoutExpired:
            os.killpg(child.pid, signal.SIGKILL)
            child.communicate()
            raise RuntimeError("Owned socket policy probe timed out")
        if child.returncode:
            raise RuntimeError(f"{name}: {stderr}")
        receive.settimeout(1)
        if receive.recv(2) != b"ok":
            raise RuntimeError("Inherited Unix IPC was lost")
        counts = {key: drain(listener, i < 2)
                  for i, (key, listener) in enumerate(zip(
                      ["tcp4", "tcp6", "udp4", "udp6"], listeners))}
        return {"name": name, "policy": policy, "mode": mode,
                "result": json.loads(stdout), "owned_arrivals": counts}
    finally:
        receive.close()
        send.close()
        for listener in listeners:
            listener.close()


def blocked(row):
    values = row["result"]
    return (all(values[key]["socket"] == 1 or values[key]["operation"] == 1
                for key in ("tcp4", "tcp6", "udp4_sendto", "udp6_sendto",
                            "udp4_connected", "udp6_connected", "bind_tcp4",
                            "bind_tcp6", "bind_udp4", "bind_udp6"))
            and all(value == 0 for value in row["owned_arrivals"].values())
            and values["unix_pair_errno"] == 0
            and values["inherited_ipc_bytes"] == 2)


def main(verify):
    if sys.platform != "darwin":
        raise RuntimeError("The policy test requires macOS")
    policy_bytes = POLICY.read_bytes()
    variants = [
        ("stock", BASE, "raw"),
        ("legacy", BASE + LEGACY, "raw"),
        ("active", BASE, "active"),
        ("standalone", "", "only"),
        ("filtered", BASE + FILTERED, "raw"),
        ("domain", BASE + DOMAIN, "raw"),
        ("combined", BASE + FILTERED + DOMAIN, "raw"),
        ("singleton", BASE + FILTERED + DOMAIN + SINGLETON, "raw"),
    ]
    with tempfile.TemporaryDirectory(prefix="cm-net-policy-", dir="/private/tmp") as name:
        directory = Path(name)
        source = directory / "probe.cc"
        binary = directory / "probe"
        policy_copy = directory / "cm_network_policy.h"
        policy_copy.write_bytes(policy_bytes)
        source.write_text(PROBE.replace("__CORE_POLICY__", str(policy_copy)))
        compiled = subprocess.run(
            ["/usr/bin/clang++", "-std=c++20", "-Wall", "-Wextra", "-Werror",
             "-Wno-deprecated-declarations", str(source), "-lsandbox", "-o", str(binary)],
            capture_output=True, text=True)
        if compiled.returncode:
            raise RuntimeError(compiled.stderr)
        rows = [run(binary, directory, *variant) for variant in variants]
    by_name = {row["name"]: row for row in rows}
    expected_arrivals = {"tcp4": 1, "tcp6": 1, "udp4": 2, "udp6": 2}
    if by_name["stock"]["owned_arrivals"] != expected_arrivals:
        raise RuntimeError("The owned positive network control did not arrive")
    if any(not blocked(by_name[name]) for name in ("standalone", "filtered", "combined", "singleton")):
        raise RuntimeError("Explicit IP transport denials were ineffective")
    if by_name["singleton"]["result"]["unix_bind"]["operation"] != 0:
        raise RuntimeError("The exact singleton Unix socket exception was lost")
    report = {"rows": rows, "policy": str(POLICY),
              "policy_sha256": hashlib.sha256(policy_bytes).hexdigest(),
              "policy_snapshot": policy_bytes.decode(),
              "test_script_sha256": hashlib.sha256(Path(__file__).read_bytes()).hexdigest(),
              "core_started": False, "external_network_used": False,
              "active_blocked": blocked(by_name["active"])}
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S.%fZ")
    path = EVIDENCE / (stamp + "-network-policy-probe.json")
    with path.open("x") as output:
        json.dump(report, output, indent=2)
        output.write("\n")
    print(json.dumps({"evidence": str(path), "active_blocked": report["active_blocked"],
                      "results": [{"name": row["name"], "blocked": blocked(row),
                                   "arrivals": row["owned_arrivals"],
                                   "result": row["result"]} for row in rows]}))
    if verify and not report["active_blocked"]:
        raise RuntimeError("The active helper policy allowed an owned network operation")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--verify", action="store_true")
    main(parser.parse_args().verify)
