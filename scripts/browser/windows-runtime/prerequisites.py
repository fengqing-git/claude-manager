"""Exercise real Windows Python, NPFS and native seed protections without Chromium."""

import ctypes as c
from pathlib import Path
import threading
import uuid

from native_runtime import NativeRuntime, SandboxInfo
from profiles import create_identity, read_identity
from win_api import DWORD, NativeError


def pipe_round_trip(api, sid, asynchronous):
    server, client = api.local_pair(sid, asynchronous)
    error = []

    def echo():
        try:
            if asynchronous:
                data = client.read_exact(7, 5)
                client.write_all(data, 5)
            else:
                buffer = c.create_string_buffer(7)
                count = DWORD()
                api.require(api.kernel.ReadFile(client.handle, buffer, 7, c.byref(count), None), "sync_read")
                if count.value != 7:
                    raise ValueError("Synchronous CDP fixture was incomplete")
                api.require(api.kernel.WriteFile(client.handle, buffer, 7, c.byref(count), None), "sync_write")
        except Exception as failure:
            error.append(type(failure).__name__)

    thread = threading.Thread(target=echo, daemon=True)
    try:
        thread.start()
        server.write_all(b"private", 5)
        if server.read_exact(7, 5) != b"private":
            raise RuntimeError("Real Windows private pipe echo failed")
        thread.join(timeout=5)
        if thread.is_alive() or error:
            raise RuntimeError("Real Windows pipe peer did not complete")
        try:
            server.read_some(1, 0.01)
        except TimeoutError:
            return {"asynchronous_client": asynchronous, "echo_completed": True, "bounded_timeout": True}
        raise RuntimeError("Empty private channel did not time out")
    finally:
        server.close()
        client.close()
        thread.join(timeout=5)


def run(root: Path, console_sid):
    native = NativeRuntime(root)
    if native.api.current_sid() != console_sid:
        raise RuntimeError("Portable Python identity differs from native console owner")
    pipe_results = [pipe_round_trip(native.api, console_sid, value) for value in (False, True)]
    profiles = root / "state/profiles"
    profiles.mkdir(exist_ok=True)
    account = uuid.uuid4().hex
    directory = profiles / account
    create_identity(directory, account, native)
    first = read_identity(directory, account, native)
    if read_identity(directory, account, native) != first:
        raise RuntimeError("Native protected identity changed while reopening")
    (directory / "identity.bin").write_bytes(b"x" * 32)
    try:
        read_identity(directory, account, native)
    except ValueError:
        corrupt_refused = True
    else:
        raise RuntimeError("Corrupt native identity was replaced or accepted")
    another = uuid.uuid4().hex
    linked = profiles / another
    create_identity(linked, another, native)
    import os
    os.link(linked / "identity.bin", linked / "duplicate-seed.bin")
    try:
        read_identity(linked, another, native)
    except NativeError:
        hardlink_refused = True
    else:
        raise RuntimeError("A multiply-linked native identity was accepted")
    job = native.api.kernel.CreateJobObjectW(None, None)
    native.api.require(job, "empty_inspection_job")
    try:
        information = SandboxInfo(size=c.sizeof(SandboxInfo))
        code = native.library.GateInspectProcess(job, os.getpid(), c.byref(information))
        if code == 0:
            raise RuntimeError("Native process inspector accepted a foreign job member")
    finally:
        native.api.close(job)
    return {"kind": "native_windows_runtime_prerequisites", "passed": True,
            "architecture": native.architecture,
            "browser_runtime_gate": "not_run", "python_current_identity_matched": True,
            "pipes": pipe_results, "seed_stable": True, "corrupt_seed_refused": corrupt_refused,
            "hardlinked_seed_refused": hardlink_refused, "foreign_process_inspection_refused": True}
