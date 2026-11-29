"""Fixed privileged program embedded by native_packet_capture, never loaded by root from disk."""

ROOT_PROGRAM = r'''
import base64, ctypes, errno, hashlib, json, os, re, resource, selectors, signal, stat, subprocess, sys, time, uuid
from pathlib import Path

OWNER = "claude-manager/native-packet-capture-v1"
OUTPUTS = ("capture.pcapng", "capture-tcpdump.log", "capture-metadata.json", "capture-started.json", "capture-finished.json")
LIMIT = 180

def require(value, message):
    if not value:
        raise ValueError(message)

def unique(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result, "duplicate JSON field")
        result[key] = value
    return result

def decode(data):
    return json.loads(data, object_pairs_hook=unique)

def integer(value, low, high):
    return type(value) is int and low <= value <= high

def validate(request):
    require(type(request) is dict and set(request) == {"version", "owner", "account", "phase", "uid", "host_pid", "nonce", "created_unix_ms", "processes"}, "invalid request fields")
    require(type(request["version"]) is int and request["version"] == 1 and request["owner"] == OWNER and type(request["phase"]) is int and request["phase"] == 1, "invalid request scope")
    require(type(request["account"]) is str and str(uuid.UUID(request["account"])) == request["account"], "invalid account")
    require(type(request["nonce"]) is str and re.fullmatch(r"[0-9a-f]{32}", request["nonce"]), "invalid nonce")
    require(integer(request["uid"], 1, 2**31 - 1) and integer(request["host_pid"], 2, 2**31 - 1), "invalid requester")
    require(integer(request["created_unix_ms"], 1, 2**63 - 1) and -2000 <= time.time()*1000-request["created_unix_ms"] <= 600000, "capture request expired")
    rows = request["processes"]
    require(type(rows) is list and 5 <= len(rows) <= 64, "invalid process count")
    pids, roles = set(), []
    for row in rows:
        require(type(row) is dict and set(row) == {"pid", "role", "start_time_us", "executable"}, "invalid process fields")
        require(integer(row["pid"], 2, 2**31 - 1) and row["pid"] not in pids and integer(row["start_time_us"], 1, 2**63 - 1), "invalid process identity")
        require(type(row["executable"]) is str and len(row["executable"]) <= 4096 and row["executable"].startswith("/") and "\0" not in row["executable"], "invalid executable")
        role, name = row["role"], Path(row["executable"]).name
        allowed = {"browser":{"Chromium"}, "renderer":{"Chromium Helper (Renderer)"},
                   "gpu":{"Chromium Helper", "Chromium Helper (GPU)"},
                   "utility":{"Chromium Helper", "Chromium Helper (Renderer)"}}
        require(role in {*allowed, "test-host"}, "invalid process role")
        if role == "test-host":
            require(row["pid"] == request["host_pid"] and re.fullmatch(r"cm_daemon-[0-9a-f]{16}", name), "not the Rust acceptance host")
        else:
            require(name in allowed[role], "unexpected Core program")
        roles.append(role)
        pids.add(row["pid"])
    require(roles.count("browser") == roles.count("test-host") == 1 and {"renderer","gpu","utility"}.issubset(roles), "incomplete Core process set")
    app = next(Path(row["executable"]).parents[2] for row in rows if row["role"] == "browser")
    require(app.name == "Chromium.app" and all(row["role"] == "test-host" or Path(row["executable"]).is_relative_to(app) for row in rows), "Core programs span different bundles")
    return request

class BsdInfo(ctypes.Structure):
    _fields_ = [(name, ctypes.c_uint32) for name in (
        "flags","status","xstatus","pid","ppid","uid","gid","ruid","rgid","svuid","svgid","reserved")]
    _fields_ += [("comm",ctypes.c_char*16),("name",ctypes.c_char*32)]
    _fields_ += [(name,ctypes.c_uint32) for name in ("nfiles","pgid","jobc","tdev","tpgid","nice")]
    _fields_ += [("start_sec",ctypes.c_uint64),("start_usec",ctypes.c_uint64)]

def identity(pid):
    library = ctypes.CDLL("/usr/lib/libproc.dylib", use_errno=True)
    library.proc_pidinfo.argtypes = [ctypes.c_int,ctypes.c_int,ctypes.c_uint64,ctypes.c_void_p,ctypes.c_int]
    library.proc_pidinfo.restype = ctypes.c_int
    library.proc_pidpath.argtypes = [ctypes.c_int,ctypes.c_void_p,ctypes.c_uint32]
    library.proc_pidpath.restype = ctypes.c_int
    def bsd():
        value = BsdInfo()
        ctypes.set_errno(0)
        size = library.proc_pidinfo(pid,3,0,ctypes.byref(value),ctypes.sizeof(value))
        if size == 0 and ctypes.get_errno() == errno.ESRCH:
            return None
        require(size == ctypes.sizeof(value) and value.pid == pid, "capture process inspection failed")
        return {"pid":pid,"uid":value.uid,"ppid":value.ppid,"start_time_us":value.start_sec*1000000+value.start_usec,
                "executable":None,"state":"zombie" if value.status == 5 else "alive"}
    result, path = bsd(), ctypes.create_string_buffer(4096)
    if result is None or result["state"] == "zombie":
        return result
    ctypes.set_errno(0)
    length = library.proc_pidpath(pid,path,4096)
    if length <= 0 and ctypes.get_errno() == errno.ESRCH:
        return {**result,"state":"exited"}
    require(length > 0,"capture executable inspection failed")
    after = bsd()
    return {**(after or {**result,"state":"exited"}),"executable":path.value.decode("utf-8")}

def children(pid):
    library = ctypes.CDLL("/usr/lib/libproc.dylib", use_errno=True)
    library.proc_listpids.argtypes = [ctypes.c_uint32,ctypes.c_uint32,ctypes.c_void_p,ctypes.c_int]
    library.proc_listpids.restype = ctypes.c_int
    buffer = (ctypes.c_int * 257)()
    ctypes.set_errno(0)
    size = library.proc_listpids(6,pid,buffer,ctypes.sizeof(buffer))
    require(0 <= size < ctypes.sizeof(buffer) and size % ctypes.sizeof(ctypes.c_int) == 0,
            "test child inventory failed or exceeded its bound")
    require(size != 0 or ctypes.get_errno() in (0,errno.ESRCH),"test child inventory is unavailable")
    return {value for value in buffer[:size//ctypes.sizeof(ctypes.c_int)] if value > 0}

def scope_error(report, reason, evidence):
    if report is not None:
        report["process_scope_complete"] = False
        report["process_scope_error"] = {"reason":reason,"evidence":evidence}
    raise ValueError(reason)

def verify_processes(request, report=None, require_live=False):
    found = []
    for row in request["processes"]:
        current = identity(row["pid"])
        if current is None:
            found.append({"pid":row["pid"],"role":row["role"],"state":"exited","observed":None})
            continue
        if (current["uid"] != request["uid"] or any(current[key] != row[key] for key in ("pid","start_time_us"))
                or (current["state"] == "alive" and current["executable"] != row["executable"])):
            scope_error(report,"capture process identity changed",{"requested":row,"observed":current})
        if row["role"] != "test-host" and current["ppid"] != request["host_pid"]:
            scope_error(report,"Core is not owned by the test host",{"requested":row,"observed":current})
        found.append({**current,"role":row["role"]})
    live_roles = {row["role"] for row in found if row["state"] == "alive"}
    if "test-host" not in live_roles or (require_live and not {"browser","renderer","gpu","utility"}.issubset(live_roles)):
        scope_error(report,"required capture processes are no longer alive",found)
    requested = {row["pid"] for row in request["processes"]}
    app = next(Path(row["executable"]).parents[2] for row in request["processes"] if row["role"] == "browser")
    pending, discovered = [request["host_pid"]], {request["host_pid"]}
    while pending:
        parent = pending.pop()
        for pid in children(parent):
            if pid not in requested:
                current = identity(pid)
                if current is None or current["executable"] is None:
                    scope_error(report,"new test child exited before its executable could be verified",{"pid":pid,"observed":current})
                if Path(current["executable"]).is_relative_to(app):
                    scope_error(report,"unexpected Core process is outside the capture filter",current)
            if pid not in discovered:
                discovered.add(pid)
                if len(discovered) > 256:
                    scope_error(report,"test descendant inventory exceeded its bound",{"count":len(discovered)})
                pending.append(pid)
    if report is not None:
        report["process_checks"] = report.get("process_checks",0)+1
        report.setdefault("initial_process_observations",found)
        report["last_process_observations"] = found
        report["exited_processes"] = sorted(set(report.get("exited_processes",[])) | {row["pid"] for row in found if row["state"] != "alive"})
    return found

def directory(path):
    require(type(path) is str and 1 <= len(path) <= 4096 and "\0" not in path, "invalid request path")
    path = Path(path)
    require(path.is_absolute() and path.name == "capture-request.json" and all(part not in (".","..") for part in path.parts), "invalid request path")
    fd = os.open("/", os.O_RDONLY | os.O_DIRECTORY)
    try:
        for part in path.parent.parts[1:]:
            newer = os.open(part, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=fd)
            os.close(fd)
            fd = newer
        return fd
    except BaseException:
        os.close(fd)
        raise

def read_file(fd, name, uid, limit=16384, allow_empty=False):
    opened = os.open(name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=fd)
    try:
        metadata = os.fstat(opened)
        require(stat.S_ISREG(metadata.st_mode) and metadata.st_nlink == 1 and metadata.st_uid == uid and metadata.st_mode & 0o077 == 0 and (allow_empty or metadata.st_size > 0) and metadata.st_size <= limit, "not a private request file")
        data = os.read(opened, limit+1)
        if allow_empty and len(data) != metadata.st_size:
            raise BlockingIOError("completion is still being written")
        require(len(data) == metadata.st_size and len(data) <= limit, "request changed while reading")
        return data, metadata
    finally:
        os.close(opened)

def inspect(path):
    fd = directory(path)
    try:
        info = os.fstat(fd)
        require(stat.S_ISDIR(info.st_mode) and info.st_mode & 0o077 == 0 and info.st_uid != 0, "capture directory must belong privately to the test user")
        marker, _ = read_file(fd,".cm-native-acceptance.json",info.st_uid)
        require(decode(marker) == {"owner":"claude-manager/native-acceptance-v1"},"not a dedicated acceptance directory")
        data, request_info = read_file(fd, "capture-request.json", info.st_uid)
        request = validate(decode(data))
        require(request["uid"] == info.st_uid, "capture user differs from directory owner")
        verify_processes(request,require_live=True)
        seal = {"path":str(path),"uid":info.st_uid,"directory":[info.st_dev,info.st_ino],
                "request_file":[request_info.st_dev,request_info.st_ino],"sha256":hashlib.sha256(data).hexdigest()}
        return fd, request, seal
    except BaseException:
        os.close(fd)
        raise

def metadata_filter(request):
    validate(request)
    return " or ".join(f"(pid = {pid} or epid = {pid})" for pid in sorted(row["pid"] for row in request["processes"]))

def create(fd, name, uid):
    opened = os.open(name, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600, dir_fd=fd)
    os.fchmod(opened,0o600)
    os.fchown(opened,uid,-1)
    return os.fdopen(opened,"wb",buffering=0)

def message(fd, name, uid, value):
    with create(fd,name,uid) as file:
        file.write((json.dumps(value,sort_keys=True)+"\n").encode())
        os.fsync(file.fileno())

def stop(process):
    if process.poll() is None:
        process.send_signal(signal.SIGINT)
    try:
        return process.wait(timeout=5)
    except subprocess.TimeoutExpired:
        process.terminate()
    try:
        return process.wait(timeout=2)
    except subprocess.TimeoutExpired:
        process.kill()
        return process.wait()

def reset_child_signals():
    for number in (signal.SIGINT,signal.SIGTERM,signal.SIGHUP):
        signal.signal(number,signal.SIG_DFL)
    signal.pthread_sigmask(signal.SIG_SETMASK,set())

def run(seal):
    require(os.geteuid() == 0, "administrator authorization is required")
    require(type(seal) is dict and set(seal) == {"path","uid","directory","request_file","sha256"}, "invalid authorization data")
    fd, request, actual = inspect(seal["path"])
    process = None
    try:
        require(actual == seal, "request changed after authorization")
        for name in (*OUTPUTS,"capture-complete.json"):
            try: os.stat(name,dir_fd=fd,follow_symlinks=False)
            except FileNotFoundError: continue
            raise ValueError("capture output already exists")
        uid, nonce = request["uid"], request["nonce"]
        expression = metadata_filter(request)
        command = ["/usr/sbin/tcpdump","-i","pktap,all","-Q",expression,"-n","-U","--apple-pcapng","-s","256","-w","-"]
        report = {"version":1,"nonce":nonce,"request_sha256":seal["sha256"],"command":command,
                  "processes":request["processes"],"duration_limit_seconds":LIMIT,"snaplen":256,
                  "process_scope_complete":True,"process_checks":0,"process_monitoring":"libproc_each_capture_loop",
                  "child_signal_setup":"default_INT_TERM_HUP_and_empty_mask",
                  "full_packet_containment_verified":False,"listening":False,"reason":"not_started"}
        with create(fd,"capture.pcapng",uid) as packets, create(fd,"capture-tcpdump.log",uid) as log, create(fd,"capture-metadata.json",uid) as metadata:
            began = time.monotonic()
            resource.setrlimit(resource.RLIMIT_FSIZE,(16*1024*1024,16*1024*1024))
            process = subprocess.Popen(command,stdin=subprocess.DEVNULL,stdout=packets,stderr=subprocess.PIPE,
                close_fds=True,restore_signals=True,preexec_fn=reset_child_signals,
                env={"PATH":"/usr/bin:/bin","LC_ALL":"C"})
            report["tcpdump_pid"] = process.pid
            stderr = bytearray()
            try:
                verify_processes(request,report,require_live=True)
                with selectors.DefaultSelector() as events:
                    events.register(process.stderr,selectors.EVENT_READ)
                    while time.monotonic()-began < LIMIT:
                        if process.poll() is not None:
                            report["reason"] = "tcpdump_exited"
                            break
                        verify_processes(request,report)
                        if os.fstat(packets.fileno()).st_size > 16*1024*1024:
                            report["reason"] = "capture_size_limit"
                            break
                        for event,_ in events.select(0.1):
                            data = os.read(event.fileobj.fileno(),4096)
                            log.write(data)
                            stderr.extend(data)
                            require(len(stderr) <= 16384,"tcpdump diagnostics exceeded limit")
                        if not report["listening"] and re.search(rb"(?m)^(?:tcpdump: )?listening on pktap(?:[, ]|$)",stderr):
                            report["listening"] = True
                            message(fd,"capture-started.json",uid,{"version":1,"nonce":nonce,"request_sha256":seal["sha256"],"listening":True,"tcpdump_pid":process.pid})
                        if report["listening"]:
                            try: data,_ = read_file(fd,"capture-complete.json",uid,allow_empty=True)
                            except (FileNotFoundError,BlockingIOError): pass
                            else:
                                try: complete=decode(data)
                                except json.JSONDecodeError: continue
                                require(type(complete) is dict and set(complete)=={"version","nonce","network_checks_passed","completed_unix_ms"} and type(complete["version"]) is int and complete["version"]==1 and complete["nonce"]==nonce and type(complete["network_checks_passed"]) is bool and integer(complete["completed_unix_ms"],1,2**63-1),"invalid completion marker")
                                report["completion"]=complete
                                verify_processes(request,report)
                                report["reason"]="complete"
                                break
                        elif time.monotonic()-began > 20:
                            report["reason"]="listening_timeout"
                            break
                    else:
                        report["reason"]="duration_limit"
            except BaseException as error:
                report["reason"]="capture_error"
                report["error"]=type(error).__name__
                report["error_detail"]=str(error)[:512]
                report["process_scope_complete"]=False
            finally:
                report["returncode"]=stop(process)
                try:
                    verify_processes(request,report)
                except BaseException as error:
                    report["reason"]="capture_error"
                    report["error"]=type(error).__name__
                    report["error_detail"]=str(error)[:512]
                    report["process_scope_complete"]=False
                os.set_blocking(process.stderr.fileno(),False)
                while len(stderr) <= 16384:
                    try: data=os.read(process.stderr.fileno(),min(4096,16385-len(stderr)))
                    except BlockingIOError: break
                    if not data: break
                    stderr.extend(data)
                    log.write(data)
                process.stderr.close()
                report["tcpdump_counts"]={kind.decode():int(count) for count,kind in re.findall(rb"(?m)^(\d+) packets? (captured|received by filter|dropped by kernel|dropped by interface)",stderr)}
                report["zero_kernel_drops_reported"]=report["tcpdump_counts"].get("dropped by kernel")==0
                report["diagnostics_truncated"]=len(stderr)>16384
                report["elapsed_seconds"]=round(time.monotonic()-began,3)
                report["pcap_bytes"]=os.fstat(packets.fileno()).st_size
                report["capture_completed"]=report["reason"]=="complete" and report["returncode"]==0 and report["process_scope_complete"]
                os.fsync(packets.fileno())
                os.fsync(log.fileno())
                metadata.write((json.dumps(report,sort_keys=True)+"\n").encode())
                os.fsync(metadata.fileno())
                message(fd,"capture-finished.json",uid,{"version":1,"nonce":nonce,
                    "capture_completed":report["capture_completed"],"returncode":report["returncode"]})
        print(json.dumps({"capture_completed":report["capture_completed"],"reason":report["reason"],"output":str(Path(seal["path"]).parent)}))
        require(report["capture_completed"],"packet capture did not complete")
    finally:
        if process is not None and process.poll() is None:
            stop(process)
        os.close(fd)

if __name__ == "__main__":
    require(len(sys.argv)==2 and len(sys.argv[1]) <= 32768,"invalid authorization capsule")
    run(decode(base64.b64decode(sys.argv[1],validate=True)))
'''
