import copy
import base64
import io
import json
import os
from pathlib import Path
import shlex
import subprocess
import sys
import tempfile
import time
import unittest
from unittest import mock

import native_packet_capture as capture
from native_packet_capture_root import ROOT_PROGRAM


def request():
    app = "/private/test/Chromium.app/Contents"
    roles = [(100,"test-host","/private/test/cm_daemon-0123456789abcdef"),
             (101,"browser",app+"/MacOS/Chromium"),
             (102,"renderer",app+"/Frameworks/Chromium Helper (Renderer)"),
             (103,"gpu",app+"/Frameworks/Chromium Helper (GPU)"),
             (104,"utility",app+"/Frameworks/Chromium Helper")]
    return {"version":1,"owner":"claude-manager/native-packet-capture-v1",
            "account":"b1530932-93ef-4cf6-9b34-42fa0c1f92f0","phase":1,"uid":os.getuid(),
            "host_pid":100,"nonce":"a"*32,"created_unix_ms":int(time.time()*1000),
            "processes":[{"pid":pid,"role":role,"start_time_us":1000000+pid,
                          "executable":path} for pid,role,path in roles]}


class CaptureTests(unittest.TestCase):
    def setUp(self):
        self.api = capture.functions()
        self.root = tempfile.TemporaryDirectory()
        self.addCleanup(self.root.cleanup)
        self.path = Path(self.root.name).resolve()
        (self.path/".cm-native-acceptance.json").write_text(
            '{"owner":"claude-manager/native-acceptance-v1"}')
        (self.path/".cm-native-acceptance.json").chmod(0o600)
        self.request = request()
        self.file = self.path/"capture-request.json"
        self.save(self.request)
        self.api["identity"] = self.identity
        self.api["children"] = lambda pid: {row["pid"] for row in self.request["processes"] if row["pid"] != 100} if pid == 100 else set()

    def save(self, value):
        self.file.write_text(json.dumps(value))
        self.file.chmod(0o600)

    def identity(self, pid):
        row = next(row for row in self.request["processes"] if row["pid"] == pid)
        return {**row,"uid":self.request["uid"],"ppid":100 if pid != 100 else 10,"state":"alive"}

    def inspect(self):
        fd, value, seal = self.api["inspect"](str(self.file))
        os.close(fd)
        return value, seal

    def test_exact_filter_has_only_the_validated_pid_and_epid_set(self):
        value,_ = self.inspect()
        self.assertEqual(self.api["metadata_filter"](value),
            " or ".join(f"(pid = {pid} or epid = {pid})" for pid in range(100,105)))
        for key, bad in [("pid",True),("pid",0),("pid","1 or pid=2"),
                         ("executable","/bin/sh"),("role","unrelated")]:
            value = copy.deepcopy(self.request)
            value["processes"][2][key] = bad
            with self.subTest(key=key,bad=bad), self.assertRaises((ValueError,TypeError)):
                self.api["metadata_filter"](value)

    def test_upstream_gpu_and_utility_helper_variants_remain_valid(self):
        value = copy.deepcopy(self.request)
        value["processes"][3]["executable"] = "/private/test/Chromium.app/Contents/Frameworks/Chromium Helper"
        value["processes"][4]["executable"] = "/private/test/Chromium.app/Contents/Frameworks/Chromium Helper (Renderer)"
        self.api["validate"](value)

    def test_refuses_reused_foreign_or_reparented_processes(self):
        original = self.identity
        for change in ({"start_time_us":1},{"uid":os.getuid()+1},{"ppid":999}):
            self.api["identity"] = lambda pid, change=change: {**original(pid), **(change if pid==102 else {})}
            with self.subTest(change=change), self.assertRaises(ValueError):
                self.inspect()

    def test_exited_or_zombie_renderer_stays_in_filter_while_live_roles_remain(self):
        extra = {**self.request["processes"][2],"pid":105,"start_time_us":1000105}
        self.request["processes"].append(extra)
        self.save(self.request)
        original = self.identity
        for dead in (None, {**original(102),"state":"zombie","executable":None}):
            self.api["identity"] = lambda pid: dead if pid == 102 else original(pid)
            value, _ = self.inspect()
            self.assertIn("(pid = 102 or epid = 102)",self.api["metadata_filter"](value))
            report = {}
            rows = self.api["verify_processes"](value,report,require_live=True)
            self.assertIn(102,report["exited_processes"])
            self.assertIn(next(row for row in rows if row["pid"] == 102)["state"],{"exited","zombie"})

    def test_start_requires_every_live_role_and_exited_pid_cannot_be_reused(self):
        original = self.identity
        self.api["identity"] = lambda pid: None if pid == 102 else original(pid)
        with self.assertRaises(ValueError): self.inspect()
        self.api["verify_processes"](self.request)
        self.api["identity"] = lambda pid: {**original(pid),**({"start_time_us":9999,"state":"zombie","executable":None} if pid == 102 else {})}
        report = {}
        with self.assertRaises(ValueError): self.api["verify_processes"](self.request,report)
        self.assertFalse(report["process_scope_complete"])
        self.assertEqual(report["process_scope_error"]["evidence"]["observed"]["start_time_us"],9999)

    def test_new_core_descendant_is_rejected_without_expanding_the_filter(self):
        original = self.identity
        root = "/private/test/Chromium.app/Contents"
        extra = {106:{"pid":106,"uid":self.request["uid"],"ppid":100,"start_time_us":1000106,
                      "state":"alive","executable":"/usr/bin/codesign"},
                 107:{"pid":107,"uid":self.request["uid"],"ppid":106,"start_time_us":1000107,
                      "state":"alive","executable":root+"/Frameworks/Chromium Helper (Renderer)"}}
        self.api["identity"] = lambda pid: extra[pid] if pid in extra else original(pid)
        self.api["children"] = lambda pid: {101,102,103,104,106} if pid == 100 else ({107} if pid == 106 else set())
        report = {}
        with self.assertRaises(ValueError): self.api["verify_processes"](self.request,report)
        self.assertFalse(report["process_scope_complete"])
        self.assertEqual(report["process_scope_error"]["evidence"],extra[107])
        self.assertNotIn("pid = 107",self.api["metadata_filter"](self.request))

    def test_libproc_exit_requires_esrch_and_zombie_retains_identity(self):
        api = capture.functions()
        library = mock.Mock()
        def unavailable(*_):
            api["ctypes"].set_errno(api["errno"].ESRCH)
            return 0
        library.proc_pidinfo.side_effect = unavailable
        with mock.patch.object(api["ctypes"],"CDLL",return_value=library):
            self.assertIsNone(api["identity"](102))
            def denied(*_):
                api["ctypes"].set_errno(api["errno"].EPERM)
                return 0
            library.proc_pidinfo.side_effect = denied
            with self.assertRaises(ValueError): api["identity"](102)
            def zombie(pid, flavor, arg, pointer, size):
                value = api["ctypes"].cast(pointer,api["ctypes"].POINTER(api["BsdInfo"])).contents
                value.pid,value.status,value.uid,value.ppid,value.start_sec,value.start_usec = pid,5,self.request["uid"],100,1,102
                return size
            library.proc_pidinfo.side_effect = zombie
            result = api["identity"](102)
            self.assertEqual((result["state"],result["uid"],result["ppid"],result["start_time_us"]),
                             ("zombie",self.request["uid"],100,1000102))
            library.proc_pidpath.assert_not_called()

    def test_libproc_child_query_uses_ppid_filter_and_rejects_full_buffer(self):
        api = capture.functions()
        library = mock.Mock()
        def listing(kind, parent, buffer, size):
            self.assertEqual((kind,parent),(6,100))
            buffer[0],buffer[1] = 101,102
            return 2*api["ctypes"].sizeof(api["ctypes"].c_int)
        library.proc_listpids.side_effect = listing
        with mock.patch.object(api["ctypes"],"CDLL",return_value=library):
            self.assertEqual(api["children"](100),{101,102})
            library.proc_listpids.side_effect = lambda kind, parent, buffer, size: size
            with self.assertRaises(ValueError): api["children"](100)

    def test_private_input_refuses_symlinks_hardlinks_duplicates_and_expired_requests(self):
        linked = self.path/"linked"
        linked.symlink_to(self.path, target_is_directory=True)
        with self.assertRaises(OSError):
            self.api["inspect"](str(linked/"capture-request.json"))
        alias = self.path/"alias"
        os.link(self.file,alias)
        with self.assertRaises(ValueError): self.inspect()
        alias.unlink()
        self.file.chmod(0o644)
        with self.assertRaises(ValueError): self.inspect()
        self.file.chmod(0o600)
        self.request["created_unix_ms"] -= 601000
        self.save(self.request)
        with self.assertRaises(ValueError): self.inspect()
        with self.assertRaises(ValueError): self.api["decode"]('{"pid":1,"pid":2}')

    def test_authorization_embeds_the_fixed_source_and_capsule_as_single_arguments(self):
        _, seal = self.inspect()
        seal["path"] = "/private/a'$(touch NEVER)/capture-request.json"
        command = shlex.split(capture.authorization_command(seal))
        self.assertEqual(command[:3],["/usr/bin/python3","-I","-c"])
        self.assertEqual(command[3],ROOT_PROGRAM)
        self.assertEqual(len(command),5)
        decoded = self.api["decode"](self.api["base64"].b64decode(command[4]))
        self.assertEqual(decoded,seal)

    def test_proc_identity_layout_matches_the_macos_bsd_info_contract(self):
        info = self.api["BsdInfo"]
        self.assertEqual(self.api["ctypes"].sizeof(info),136)
        self.assertEqual(info.uid.offset,20)
        self.assertEqual(info.start_sec.offset,120)
        self.assertEqual(info.start_usec.offset,128)

    def test_changed_request_is_rejected_after_authorization_before_any_spawn(self):
        _, seal = self.inspect()
        self.request["nonce"] = "b"*32
        self.save(self.request)
        with mock.patch.object(self.api["os"],"geteuid",return_value=0), \
             mock.patch.object(self.api["subprocess"],"Popen") as spawn:
            with self.assertRaises(ValueError): self.api["run"](seal)
            spawn.assert_not_called()

    def test_stop_waits_and_escalates_only_the_supplied_child(self):
        child = mock.Mock()
        child.poll.return_value = None
        child.wait.side_effect = [self.api["subprocess"].TimeoutExpired("owned",5),
                                  self.api["subprocess"].TimeoutExpired("owned",2),0]
        self.assertEqual(self.api["stop"](child),0)
        child.send_signal.assert_called_once_with(self.api["signal"].SIGINT)
        child.terminate.assert_called_once_with()
        child.kill.assert_called_once_with()
        self.assertEqual(child.wait.call_count,3)

    def test_capture_child_resets_inherited_ignored_and_blocked_termination_signals(self):
        script = r'''
import base64,json,os,signal,subprocess,sys
namespace={"__name__":"signal_inheritance_test"}
exec(compile(base64.b64decode(sys.argv[1]),"<fixed-capture-program>","exec"),namespace)
signals=(signal.SIGINT,signal.SIGTERM,signal.SIGHUP)
for number in signals: signal.signal(number,signal.SIG_IGN)
signal.pthread_sigmask(signal.SIG_BLOCK,signals)
children=[]
rows=[]
try:
    for number in signals:
        options=dict(stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,
                     close_fds=True,restore_signals=True)
        baseline=subprocess.Popen(["/bin/sleep","5"],**options)
        children.append(baseline)
        baseline.send_signal(number)
        try:
            baseline.wait(timeout=0.15)
            inherited=False
        except subprocess.TimeoutExpired:
            inherited=True
            baseline.kill()
            baseline.wait(timeout=2)
        fixed=subprocess.Popen(["/bin/sleep","5"],preexec_fn=namespace["reset_child_signals"],**options)
        children.append(fixed)
        fixed.send_signal(number)
        rows.append({"signal":int(number),"baseline_ignored":inherited,"fixed_returncode":fixed.wait(timeout=2)})
finally:
    for child in children:
        if child.poll() is None: child.kill()
        child.wait(timeout=2)
print(json.dumps({"uid":os.geteuid(),"rows":rows,"children_reaped":all(child.poll() is not None for child in children)}))
'''
        result = subprocess.run([sys.executable,"-I","-c",script,
            base64.b64encode(ROOT_PROGRAM.encode()).decode()],capture_output=True,text=True,timeout=15,check=True)
        value = json.loads(result.stdout)
        self.assertEqual(value["uid"],os.geteuid())
        self.assertTrue(value["children_reaped"])
        self.assertEqual(len(value["rows"]),3)
        for row in value["rows"]:
            self.assertTrue(row["baseline_ignored"])
            self.assertEqual(row["fixed_returncode"],-row["signal"])

    def test_duration_limit_stops_without_publishing_a_false_listening_marker(self):
        _, seal = self.inspect()
        processes = []
        class Process:
            pid = 501
            def __init__(self, *args, **kwargs):
                read, write = os.pipe()
                os.close(write)
                self.stderr = os.fdopen(read,"rb",buffering=0)
                self.waited = False
                self.signals = []
                processes.append(self)
            def poll(self): return 0 if self.waited else None
            def send_signal(self, value): self.signals.append(value)
            def wait(self, timeout=None): self.waited=True; return 0
        with mock.patch.object(self.api["os"],"geteuid",return_value=0), \
             mock.patch.object(self.api["resource"],"setrlimit"), \
             mock.patch.object(self.api["subprocess"],"Popen",Process), \
             mock.patch.object(self.api["time"],"monotonic",side_effect=[0,180,180]), \
             mock.patch("sys.stdout",new_callable=io.StringIO):
            with self.assertRaises(ValueError): self.api["run"](seal)
        self.assertFalse((self.path/"capture-started.json").exists())
        self.assertTrue(processes[0].waited)
        self.assertEqual(processes[0].signals,[self.api["signal"].SIGINT])
        metadata = json.loads((self.path/"capture-metadata.json").read_text())
        self.assertEqual(metadata["reason"],"duration_limit")
        self.assertFalse(metadata["capture_completed"])

    def test_new_core_after_listening_is_detected_during_the_capture_loop(self):
        _, seal = self.inspect()
        checks = 0
        def children(pid):
            nonlocal checks
            if pid != 100:
                return set()
            checks += 1
            return {101,102,103,104} | ({106} if checks >= 4 else set())
        original = self.identity
        extra = {**original(102),"pid":106,"start_time_us":1000106}
        self.api["children"] = children
        self.api["identity"] = lambda pid: extra if pid == 106 else original(pid)
        processes = []
        class Process:
            pid = 502
            def __init__(self, *args, **kwargs):
                read, write = os.pipe()
                os.write(write,b"tcpdump: listening on pktap, link-type PKTAP\n")
                os.close(write)
                self.stderr = os.fdopen(read,"rb",buffering=0)
                self.waited = False
                self.signals = []
                processes.append(self)
            def poll(self): return 0 if self.waited else None
            def send_signal(self, value): self.signals.append(value)
            def wait(self, timeout=None): self.waited=True; return 0
        with mock.patch.object(self.api["os"],"geteuid",return_value=0), \
             mock.patch.object(self.api["resource"],"setrlimit"), \
             mock.patch.object(self.api["subprocess"],"Popen",Process), \
             mock.patch("sys.stdout",new_callable=io.StringIO):
            with self.assertRaises(ValueError): self.api["run"](seal)
        metadata = json.loads((self.path/"capture-metadata.json").read_text())
        self.assertTrue((self.path/"capture-started.json").exists())
        self.assertGreaterEqual(metadata["process_checks"],2)
        self.assertFalse(metadata["capture_completed"])
        self.assertFalse(metadata["process_scope_complete"])
        self.assertEqual(metadata["process_scope_error"]["evidence"]["pid"],106)
        self.assertNotIn("pid = 106",metadata["command"][metadata["command"].index("-Q")+1])
        self.assertTrue(processes[0].waited)

    def test_root_capture_waits_for_listening_reaps_only_its_child_and_never_replaces_files(self):
        _, seal = self.inspect()
        processes = []
        output = self.path
        request_value = self.request

        class Process:
            pid = 500
            def __init__(self, command, **kwargs):
                self.command, self.signals, self.waited = command, [], False
                read, write = os.pipe()
                os.write(write,b"tcpdump: listening on pktap, link-type PKTAP\n")
                os.close(write)
                self.stderr = os.fdopen(read,"rb",buffering=0)
                processes.append(self)
                done={"version":1,"nonce":request_value["nonce"],"network_checks_passed":True,
                      "completed_unix_ms":int(time.time()*1000)}
                (output/"capture-complete.json").write_text(json.dumps(done))
                (output/"capture-complete.json").chmod(0o600)
            def poll(self): return 0 if self.waited else None
            def send_signal(self, value): self.signals.append(value)
            def wait(self, timeout=None): self.waited=True; return 0
            def terminate(self): raise AssertionError("graceful stop should suffice")
            def kill(self): raise AssertionError("graceful stop should suffice")

        with mock.patch.object(self.api["os"],"geteuid",return_value=0), \
             mock.patch.object(self.api["resource"],"setrlimit") as limit, \
             mock.patch.object(self.api["subprocess"],"Popen",Process), \
             mock.patch("sys.stdout",new_callable=io.StringIO):
            self.api["run"](seal)
        self.assertEqual(len(processes),1)
        self.assertTrue(processes[0].waited)
        self.assertEqual(processes[0].signals,[self.api["signal"].SIGINT])
        command=processes[0].command
        self.assertEqual(command[:3],["/usr/sbin/tcpdump","-i","pktap,all"])
        self.assertEqual(command[command.index("-Q")+1],self.api["metadata_filter"](self.request))
        self.assertEqual(limit.call_args.args[1],(16*1024*1024,16*1024*1024))
        marker=json.loads((output/"capture-started.json").read_text())
        self.assertTrue(marker["listening"])
        metadata=json.loads((output/"capture-metadata.json").read_text())
        self.assertTrue(metadata["capture_completed"])
        self.assertFalse(metadata["full_packet_containment_verified"])
        self.assertEqual(metadata["duration_limit_seconds"],180)
        finished=json.loads((output/"capture-finished.json").read_text())
        self.assertTrue(finished["capture_completed"])
        self.assertEqual(finished["nonce"],self.request["nonce"])
        self.assertEqual(finished["returncode"],0)
        with mock.patch.object(self.api["os"],"geteuid",return_value=0), \
             mock.patch.object(self.api["subprocess"],"Popen") as spawn:
            with self.assertRaises(ValueError): self.api["run"](seal)
            spawn.assert_not_called()


if __name__ == "__main__":
    unittest.main()
