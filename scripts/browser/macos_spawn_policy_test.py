#!/usr/bin/env python3
"""Exercise the active Core's helper policy without starting a browser."""

import json
import os
import signal
import socket
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
POLICY = ROOT / "target/browser-engine/macos-arm64/src/sandbox/mac/cm_network_policy.h"

PROBE = r'''
#include <arpa/inet.h>
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <sandbox.h>
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <unistd.h>
#include "POLICY_PATH"

extern char **environ;

int main(int argc, char **argv) {
  if (argc != 3) return 99;
  const int channel = atoi(argv[1]);
  const int port = atoi(argv[2]);
  char *error = nullptr;
  if (sandbox_init(sandbox::kCmNetworkOnly, 0, &error)) {
    fprintf(stderr, "sandbox_init: %s\n", error ? error : "unknown");
    sandbox_free_error(error);
    return 98;
  }
  const int file = open("/dev/null", O_RDONLY);
  const bool file_ok = file >= 0;
  if (file >= 0) close(file);
  void *library = dlopen("/usr/lib/libz.1.dylib", RTLD_NOW | RTLD_LOCAL);
  const bool library_ok = library != nullptr;
  if (library) dlclose(library);
  const ssize_t ipc = write(channel, "ok", 2);

  errno = 0;
  pid_t forked = fork();
  const int fork_error = forked < 0 ? errno : 0;
  if (forked == 0) _exit(0);
  if (forked > 0) waitpid(forked, nullptr, 0);

  char *arguments[] = {const_cast<char *>("/usr/bin/true"), nullptr};
  pid_t child = 0;
  const int spawn_error = posix_spawn(&child, arguments[0], nullptr, nullptr,
                                       arguments, environ);
  if (spawn_error == 0) waitpid(child, nullptr, 0);

  int network_error = 0;
  const int remote = socket(AF_INET, SOCK_STREAM, 0);
  if (remote < 0) {
    network_error = errno;
  } else {
    sockaddr_in address{};
    address.sin_family = AF_INET;
    address.sin_port = htons(port);
    address.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    errno = 0;
    network_error = connect(remote, reinterpret_cast<sockaddr *>(&address),
                            sizeof(address)) < 0 ? errno : 0;
    close(remote);
  }

  errno = 0;
  execv(arguments[0], arguments);
  const int exec_error = errno;
  printf("{\"file\":%d,\"library\":%d,\"ipc\":%ld,"
         "\"fork_errno\":%d,\"spawn_errno\":%d,\"exec_errno\":%d,"
         "\"network_errno\":%d}\n", file_ok, library_ok, ipc,
         fork_error, spawn_error, exec_error, network_error);
}
'''


def main():
    if sys.platform != "darwin":
        raise RuntimeError("The helper policy probe requires macOS")
    if not POLICY.is_file():
        raise RuntimeError("The prepared macOS Core policy is missing")
    with tempfile.TemporaryDirectory(prefix="cm-helper-policy-") as name:
        directory = Path(name)
        source = directory / "probe.cc"
        binary = directory / "probe"
        source.write_text(PROBE.replace("POLICY_PATH", str(POLICY)))
        compiled = subprocess.run(
            ["/usr/bin/clang++", "-std=c++20", "-Wall", "-Wextra", "-Werror",
             "-Wno-deprecated-declarations", str(source), "-lsandbox",
             "-o", str(binary)], capture_output=True, text=True)
        if compiled.returncode:
            raise RuntimeError(compiled.stderr)
        receive, send = socket.socketpair()
        with receive, send, socket.socket() as listener:
            listener.bind(("127.0.0.1", 0))
            listener.listen(1)
            listener.setblocking(False)
            child = subprocess.Popen(
                [str(binary), str(send.fileno()), str(listener.getsockname()[1])],
                pass_fds=(send.fileno(),), stdout=subprocess.PIPE,
                stderr=subprocess.PIPE, text=True, start_new_session=True)
            try:
                stdout, stderr = child.communicate(timeout=10)
            except subprocess.TimeoutExpired:
                os.killpg(child.pid, signal.SIGKILL)
                child.communicate()
                raise RuntimeError("Owned helper policy probe timed out")
            if child.returncode:
                raise RuntimeError(f"Helper policy probe failed: {stderr}")
            receive.settimeout(2)
            if receive.recv(2) != b"ok":
                raise RuntimeError("Inherited private IPC stopped working")
            result = json.loads(stdout)
            expected = {"file": 1, "library": 1, "ipc": 2,
                        "fork_errno": 1, "spawn_errno": 1,
                        "exec_errno": 1, "network_errno": 1}
            if result != expected:
                raise RuntimeError(f"Unexpected helper policy result: {result}")
            try:
                connection, _ = listener.accept()
            except BlockingIOError:
                pass
            else:
                connection.close()
                raise RuntimeError("The helper reached the host TCP listener")
            print(json.dumps({"policy": str(POLICY), "result": result,
                              "owned_tcp_arrivals": 0, "core_started": False}))


if __name__ == "__main__":
    main()
