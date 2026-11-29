"""Exercise real dispatcher argv, mode isolation, denial and parent-death cleanup."""

from __future__ import annotations

import ctypes
from ctypes import wintypes
import hashlib
import json
from pathlib import Path
import subprocess
import time


def execute(arguments, directory, environment, expected=0):
    result = subprocess.run(arguments, cwd=directory, env=environment,
                            capture_output=True, timeout=30, check=False)
    if result.returncode != expected:
        raise RuntimeError(f"Dispatcher fixture exited {result.returncode}, expected {expected}")
    return result.stdout.decode()


def verify(previous, source, output, python, environment):
    fixture = source / "out/CmDispatcherFixtures" / output.name
    fixture.mkdir(parents=True)
    known = fixture / "abc.data"
    known.write_bytes(b"abc")
    contract = execute([str(output / "contract-test.exe"), str(known)], fixture, environment)
    probe = fixture / "mode.py"
    probe.write_text("import json,os,sys\nprint(json.dumps({'mode':os.environ.get('DEPOT_TOOLS_WIN_TOOLCHAIN'),'args':sys.argv[1:]}))\n")
    installed = Path("C:/Program Files (x86)/Microsoft Visual Studio/2022/BuildTools")
    samples = ["", "with spaces", 'quote"end', "C:\\space path\\", "a\\\\\"b", str(installed), str(previous / "portable-toolchain")]
    dispatcher = output / "gn-python.exe"
    env = {**environment, "DEPOT_TOOLS_WIN_TOOLCHAIN": "1"}
    normal = json.loads(execute([str(dispatcher), str(probe), *samples], fixture, env))
    if normal != {"mode": "0", "args": samples}:
        raise ValueError("The native dispatcher changed argv or leaked packaged mode")
    shadow = fixture / "setup_toolchain.py"
    shadow.write_bytes((source / "build/toolchain/win/setup_toolchain.py").read_bytes())
    execute([str(dispatcher), str(shadow)], fixture, env, 65)
    execute([str(dispatcher), str(previous / "prepare_entry.py")], fixture, env, 65)
    setup = [str(dispatcher), str(source / "build/toolchain/win/setup_toolchain.py"),
             str(installed), str(previous / "portable-toolchain/Windows Kits/10"),
             "C:/Windows/System32", "win", "x64", "none"]
    actual = execute(setup, fixture, {**environment, "DEPOT_TOOLS_WIN_TOOLCHAIN": "0"})
    (output / "dispatched-setup.log").write_text(actual)
    if "/winsysroot" not in actual or "10.0.26100.0" in actual:
        raise ValueError("The exact pinned setup did not use packaged mode")
    for variant in (setup[:-1], [*setup, "extra"], [*setup[:2], str(previous / "portable-toolchain"), *setup[3:]],
                    [*setup[:3], str(previous / "windows-sdk"), *setup[4:]], [*setup[:6], "arm64", setup[7]]):
        execute(variant, fixture, environment, 65)
    trace = [json.loads(line) for line in (output / "invocations.jsonl").read_text().splitlines()]
    mapped = [item for item in trace if item["mode"] == 1]
    if len(mapped) != 1:
        raise ValueError("The dispatcher recorded an unexpected mapping")
    for field in ("vs_before", "vs_after"):
        if mapped[0][field + "_sha256"] != hashlib.sha256(mapped[0][field].encode()).hexdigest():
            raise ValueError("The canonical root audit hash differs")
    if Path(mapped[0]["vs_before"]) != installed or Path(mapped[0]["vs_after"]) != previous / "portable-toolchain":
        raise ValueError("The dispatcher changed an unapproved toolchain root")
    execute([str(output / "wrong-hash.exe"), *setup[1:]], fixture, environment, 65)
    (fixture / "-c").write_text("print('literal-script-file')\n")
    if execute([str(dispatcher), "-c", "raise SystemExit(98)"], fixture, env).strip() != "literal-script-file":
        raise ValueError("A script filename was interpreted as a Python option")
    streams = fixture / "streams.py"
    streams.write_text("import sys\nsys.stdout.buffer.write(sys.stdin.buffer.read())\n"
                       "sys.stderr.buffer.write(bytes(reversed(range(256))))\nsys.exit(42)\n")
    payload = bytes(range(256)) * 4
    result = subprocess.run([str(dispatcher), str(streams)], cwd=fixture, env=env,
                            input=payload, capture_output=True, timeout=30, check=False)
    if result.returncode != 42 or result.stdout != payload or result.stderr != bytes(reversed(range(256))):
        raise ValueError("The native dispatcher changed binary streams or the child exit code")
    parent_death(python, dispatcher, fixture, environment)
    return {"contract": json.loads(contract), "argv_preserved": True, "ordinary_mode_zero": True,
            "exact_setup_mode_one": True, "wrong_path_exit": 65, "outside_source_exit": 65,
            "wrong_setup_hash_exit": 65, "wrong_vs_sdk_argc_cpu_exit": 65,
            "unique_root_mapping_audited": True, "ordinary_script_roots_unchanged": True,
            "dash_filename_is_literal": True,
            "binary_stdio_and_exit42": True, "parent_death_cleanup": "passed"}


def parent_death(python, dispatcher, fixture, environment):
    kernel = ("import ctypes\nfrom ctypes import wintypes\n"
              "api=ctypes.WinDLL('kernel32',use_last_error=True,winmode=0x800)\n"
              "api.GetProcessTimes.argtypes=[wintypes.HANDLE,*([ctypes.POINTER(wintypes.FILETIME)]*4)]\n"
              "def born(handle):\n"
              " values=[wintypes.FILETIME() for _ in range(4)]\n"
              " if not api.GetProcessTimes(handle,*[ctypes.byref(v) for v in values]): raise ctypes.WinError(ctypes.get_last_error())\n"
              " return (values[0].dwHighDateTime<<32)|values[0].dwLowDateTime\n")
    worker = fixture / "worker.py"
    worker.write_text("import json,os,sys,time\nfrom pathlib import Path\n" + kernel +
                      "data={'pid':os.getpid(),'created':born(wintypes.HANDLE(-1))}\n"
                      "Path(sys.argv[1]+'.tmp').write_text(json.dumps(data))\nos.replace(sys.argv[1]+'.tmp',sys.argv[1])\ntime.sleep(120)\n")
    parent = fixture / "parent.py"
    parent.write_text("import json,os,subprocess,sys,time\nfrom pathlib import Path\n" + kernel +
                      "child=subprocess.Popen(sys.argv[1:])\n"
                      "Path('dispatcher-pid.json.tmp').write_text(json.dumps({'pid':child.pid,'created':born(child._handle)}))\n"
                      "os.replace('dispatcher-pid.json.tmp','dispatcher-pid.json')\n"
                      "while not Path('exit-parent').exists(): time.sleep(.02)\nos._exit(0)\n")
    api = ctypes.WinDLL("kernel32", use_last_error=True, winmode=0x800)
    api.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
    api.OpenProcess.restype = wintypes.HANDLE
    api.WaitForSingleObject.argtypes = [wintypes.HANDLE, wintypes.DWORD]
    api.WaitForSingleObject.restype = wintypes.DWORD
    api.TerminateProcess.argtypes = [wintypes.HANDLE, wintypes.UINT]
    api.CloseHandle.argtypes = [wintypes.HANDLE]
    api.GetProcessTimes.argtypes = [wintypes.HANDLE, *([ctypes.POINTER(wintypes.FILETIME)] * 4)]
    api.QueryFullProcessImageNameW.argtypes = [wintypes.HANDLE, wintypes.DWORD, wintypes.LPWSTR, ctypes.POINTER(wintypes.DWORD)]
    api.GetSystemTimePreciseAsFileTime.argtypes = [ctypes.POINTER(wintypes.FILETIME)]
    began = wintypes.FILETIME()
    api.GetSystemTimePreciseAsFileTime(ctypes.byref(began))
    start = (began.dwHighDateTime << 32) | began.dwLowDateTime
    parent_process = subprocess.Popen([str(python), str(parent), str(dispatcher), str(worker), "worker-pid.json"],
                                      cwd=fixture, env=environment, creationflags=subprocess.CREATE_NEW_PROCESS_GROUP)
    handles = []
    try:
        deadline = time.monotonic() + 10
        for name, executable in (("dispatcher", dispatcher), ("worker", python)):
            data = None
            while data is None:
                try:
                    data = json.loads((fixture / (name + "-pid.json")).read_text())
                except (FileNotFoundError, json.JSONDecodeError):
                    if time.monotonic() > deadline:
                        raise TimeoutError("The owned dispatcher child did not start")
                    time.sleep(.05)
            handle = api.OpenProcess(0x100000 | 0x1000 | 1, False, data["pid"])
            if not handle:
                raise ctypes.WinError(ctypes.get_last_error())
            valid = False
            try:
                length = wintypes.DWORD(4096)
                image = ctypes.create_unicode_buffer(length.value)
                times = [wintypes.FILETIME() for _ in range(4)]
                if not api.QueryFullProcessImageNameW(handle, 0, image, ctypes.byref(length)) or not api.GetProcessTimes(handle, *[ctypes.byref(t) for t in times]):
                    raise ctypes.WinError(ctypes.get_last_error())
                created = (times[0].dwHighDateTime << 32) | times[0].dwLowDateTime
                if (Path(image.value).resolve() != executable.resolve() or created != data["created"] or created < start
                        or hashlib.sha256(Path(image.value).read_bytes()).digest() != hashlib.sha256(executable.read_bytes()).digest()):
                    raise ValueError("The PID did not identify the exact owned fixture image and creation time")
                valid = True
            finally:
                if not valid:
                    api.CloseHandle(handle)
            handles.append(handle)
        (fixture / "exit-parent").write_text("exit\n")
        parent_process.wait(timeout=5)
        if any(api.WaitForSingleObject(handle, 5000) != 0 for handle in handles):
            raise RuntimeError("The native dispatcher retained an owned child after parent death")
    finally:
        if parent_process.poll() is None:
            parent_process.terminate()
            parent_process.wait(timeout=5)
        for handle in handles:
            if api.WaitForSingleObject(handle, 0) != 0:
                api.TerminateProcess(handle, 74)
                api.WaitForSingleObject(handle, 5000)
            api.CloseHandle(handle)
