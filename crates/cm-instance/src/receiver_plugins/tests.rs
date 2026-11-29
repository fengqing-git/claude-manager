use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

use super::*;

const ID: &str = "0f6c2a8e-3b1d-4c47-9a63-1e5c0b7d2f90";

/// Loads the helper as `module`, with BASE in `folder` and ownership left alone, and runs
/// `body` with the functions below. What `body` prints is returned as JSON.
const PRELUDE: &str = r#"
import hashlib, importlib.util, io, json, os, stat, struct, sys, time, warnings, zipfile, zlib
warnings.simplefilter('ignore')
spec = importlib.util.spec_from_file_location('helper_under_test', sys.argv[1])
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)
folder = sys.argv[2]
module.BASE = os.path.join(folder, 'root', 'var', 'lib', 'cm', 'plugins')
module.OWNER = None
module.GRACE_SECONDS = 0.5
ID = '0f6c2a8e-3b1d-4c47-9a63-1e5c0b7d2f90'
OTHER = '6f1d9a3c-58e2-4b70-a1c4-2d8e9f0b7a65'
USER = 'george'
OUT = os.path.join(folder, 'out')
os.mkdir(OUT)
FILE = stat.S_IFREG | 0o644
EXEC = stat.S_IFREG | 0o755
DIR = stat.S_IFDIR | 0o755

def package(entries):
    """A zip of (name, data, unix mode) entries."""
    out = io.BytesIO()
    with zipfile.ZipFile(out, 'w', zipfile.ZIP_DEFLATED) as archive:
        for name, data, mode in entries:
            info = zipfile.ZipInfo(name)
            info.create_system = 3
            info.external_attr = mode << 16
            info.compress_type = zipfile.ZIP_DEFLATED
            archive.writestr(info, data)
    return out.getvalue()

APPLE_DOUBLE = b'\x00\x05\x16\x07\x00\x02\x00\x00Mac OS X        \x00\x01'

def mac_package(entries):
    """A zip as Finder's Compress and ditto write one: folders stored, files deflated with a
    data descriptor after the data."""
    out, central = bytearray(), bytearray()
    for name, data, mode in entries:
        raw = name.encode()
        if name.endswith('/'):
            flags, method, packed = 0, 0, b''
        else:
            compressor = zlib.compressobj(9, zlib.DEFLATED, -15)
            flags, method, packed = 8, 8, compressor.compress(data) + compressor.flush()
        sums = struct.pack('<III', zlib.crc32(data), len(packed), len(data))
        offset = len(out)
        out += struct.pack('<IHHHI', 0x04034b50, 20, flags, method, 0)
        out += (bytes(12) if flags else sums) + struct.pack('<HH', len(raw), 0) + raw + packed
        if flags:
            out += struct.pack('<I', 0x08074b50) + sums
        central += struct.pack('<IHHHHI', 0x02014b50, 0x031e, 20, flags, method, 0) + sums
        central += struct.pack('<HHHHHII', len(raw), 0, 0, 0, 0, mode << 16, offset) + raw
    count = len(entries)
    end = struct.pack('<IHHHHIIH', 0x06054b50, 0, 0, count, count, len(central), len(out), 0)
    return bytes(out + central + end)

def script(text, extra=()):
    return package([('install.sh', text.replace('OUT', OUT), FILE)] + list(extra))

def sha(data):
    return hashlib.sha256(data).hexdigest()

def install(data, plugin_id=ID, name='cm-report'):
    return module.install(plugin_id, name, sha(data), USER, data)

def refusal(call):
    try:
        call()
    except module.Refused as refused:
        return str(refused)
    return None

def plugin(*parts):
    return os.path.join(module.BASE, ID, *parts)

def tree(path):
    found = {}
    for top, folders, files in os.walk(path):
        for name in folders + files:
            full = os.path.join(top, name)
            found[os.path.relpath(full, path)] = oct(stat.S_IMODE(os.lstat(full).st_mode))
    return found

def text(path):
    with open(path) as file:
        return file.read()

def state():
    return json.loads(text(plugin('state.json')))
"#;

fn helper(folder: &Path, body: &str) -> Value {
    let script = folder.join("helper_under_test.py");
    std::fs::write(&script, HELPER).unwrap();
    let root = folder.join("test");
    std::fs::create_dir(&root).unwrap();
    let output = cm_platform::std_child_output(
        Command::new("python3")
            .arg("-I")
            .arg("-c")
            .arg(format!("{PRELUDE}\n{body}\n"))
            .arg(&script)
            .arg(&root),
    )
    .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    serde_json::from_str(stdout.trim()).unwrap_or_else(|_| panic!("not JSON: {stdout}"))
}

/// Runs `body` in a fresh folder; the helper walks from `/` without following links, so the
/// folder is the real path (not `/var/…`, a link on macOS).
fn run_helper(body: &str) -> Value {
    let folder = tempfile::tempdir().unwrap();
    let folder = std::fs::canonicalize(folder.path()).unwrap();
    let value = helper(&folder, body);
    let _ = std::fs::remove_dir_all(&folder);
    value
}

#[test]
fn an_install_unpacks_the_package_as_root_and_runs_install_sh_in_it() {
    let result = run_helper(
        r#"
data = package([
    ('pkg/', b'', DIR),
    ('pkg/install.sh', b'env > env.txt; pwd -P > cwd.txt; cat > stdin.txt; ps -o pgid= -p $$ > pgid.txt; echo $$ > pid.txt; echo hello; echo oops >&2', FILE),
    ('pkg/bin/tool', b'#!/bin/sh\n', EXEC),
    ('pkg/share/./doc.txt', b'doc', FILE),
    ('pkg/uninstall.sh', b'true', FILE),
])
# Whatever the helper's own stdin holds must not reach the script.
read_end, write_end = os.pipe()
os.write(write_end, b'LEAKED')
os.close(write_end)
os.dup2(read_end, 0)
answer = install(data)
again = install(data)
env = dict(line.split('=', 1) for line in text(plugin('files', 'env.txt')).splitlines())
staging = os.path.realpath(os.path.join(module.BASE, ID, '.new-' + sha(data)))
print(json.dumps({
    'answer': answer, 'again': again, 'state': state(), 'env': env,
    'cwd': text(plugin('files', 'cwd.txt')).strip(), 'staging': staging,
    'stdin': text(plugin('files', 'stdin.txt')),
    'pgid': text(plugin('files', 'pgid.txt')).strip(), 'pid': text(plugin('files', 'pid.txt')).strip(),
    'tree': tree(module.BASE), 'base': oct(stat.S_IMODE(os.stat(module.BASE).st_mode)),
    'sha': sha(data),
}))
"#,
    );
    assert_eq!(result["answer"], json!({"state": "installed"}));
    assert_eq!(
        result["again"],
        json!({"state": "installed", "skipped": true})
    );
    let state = &result["state"];
    assert_eq!(state["id"], ID);
    assert_eq!(state["name"], "cm-report");
    assert_eq!(state["sha256"], result["sha"]);
    assert_eq!(state["state"], "installed");
    assert_eq!(state["exitCode"], 0);
    assert_eq!(state["installedSha256"], result["sha"]);
    assert_eq!(state["output"], "hello\noops\n");
    assert!(state["at"].as_str().unwrap().ends_with('Z'));

    let env = result["env"].as_object().unwrap();
    let expected = [
        (
            "PATH",
            "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
        ),
        ("HOME", "/root"),
        ("LANG", "C.UTF-8"),
        ("CM_PLUGIN_ID", ID),
        ("CM_PLUGIN_NAME", "cm-report"),
        ("CM_ACCOUNT_USER", "george"),
    ];
    for (key, value) in expected {
        assert_eq!(env[key], value, "{key}");
    }
    assert_eq!(env["CM_PLUGIN_SHA256"], result["sha"]);
    for key in env.keys() {
        // The shell adds its own few.
        let is_shell = matches!(key.as_str(), "PWD" | "OLDPWD" | "SHLVL" | "_");
        assert!(
            is_shell || expected.iter().any(|(name, _)| name == key) || key == "CM_PLUGIN_SHA256",
            "unexpected variable {key}"
        );
    }
    assert_eq!(result["cwd"], result["staging"], "runs in the new folder");
    assert_eq!(result["stdin"], "");
    assert_eq!(result["pgid"], result["pid"], "a process group of its own");

    assert_eq!(result["base"], "0o700");
    let tree = result["tree"].as_object().unwrap();
    let mode = |path: &str| tree[&format!("{ID}/{path}")].as_str().unwrap().to_owned();
    assert_eq!(tree[ID], "0o700");
    assert_eq!(mode("state.json"), "0o600");
    assert_eq!(mode("files"), "0o755");
    assert_eq!(mode("files/install.sh"), "0o644");
    assert_eq!(mode("files/uninstall.sh"), "0o644");
    assert_eq!(mode("files/bin"), "0o755");
    assert_eq!(mode("files/bin/tool"), "0o755");
    assert_eq!(mode("files/share/doc.txt"), "0o644");
    assert!(
        !tree
            .keys()
            .any(|path| path.contains(".new-") || path.contains("pkg")),
        "{tree:?}"
    );
}

#[test]
fn a_failing_upgrade_keeps_the_old_files_and_records_the_end_of_its_output() {
    let result = run_helper(
        r#"
first = script('echo v1 >> OUT/log', [('only-v1.txt', b'1', FILE)])
install(first)
failing = script(
    'i=0; while [ $i -lt 400 ]; do echo "line $i of padding padding"; i=$((i+1)); done\n'
    'printf "bell\\a\\033[31m red\\r\\n"; echo last-line >&2; exit 7',
    [('only-v2.txt', b'2', FILE)],
)
answer = install(failing)
print(json.dumps({
    'answer': answer, 'state': state(), 'files': sorted(os.listdir(plugin('files'))),
    'folder': sorted(os.listdir(plugin())), 'sha': sha(failing), 'first': sha(first),
}))
"#,
    );
    let answer = &result["answer"];
    assert_eq!(answer["state"], "failed");
    assert_eq!(answer["exitCode"], 7);
    let output = answer["output"].as_str().unwrap();
    assert!(output.len() <= 4096, "{}", output.len());
    assert!(output.len() > 4000, "keeps a full tail: {}", output.len());
    assert!(output.ends_with("bell[31m red\nlast-line\n"), "{output}");
    assert!(!output.contains("line 0 "), "only the end is kept");
    let state = &result["state"];
    assert_eq!(state["state"], "failed");
    assert_eq!(state["exitCode"], 7);
    assert_eq!(state["sha256"], result["sha"]);
    assert_eq!(state["installedSha256"], result["first"]);
    assert_eq!(state["output"], answer["output"]);
    assert_eq!(result["files"], json!(["install.sh", "only-v1.txt"]));
    assert_eq!(result["folder"], json!(["files", "state.json"]));
}

#[test]
fn a_script_that_runs_out_of_time_is_stopped_with_its_whole_group() {
    let result = run_helper(
        r#"
module.INSTALL_SECONDS = 1
data = script(
    "sh -c 'echo $$ > OUT/child; trap \"\" TERM; exec sleep 60' &\n"
    "echo started; sleep 60"
)
started = time.monotonic()
answer = install(data)
took = time.monotonic() - started
child = int(text(os.path.join(OUT, 'child')))
gone = False
for _ in range(50):
    try:
        os.kill(child, 0)
    except ProcessLookupError:
        gone = True
        break
    time.sleep(0.1)
folder_after = sorted(os.listdir(plugin()))
# Output that never stops does not keep it from running out of time.
started = time.monotonic()
chatty = install(script('yes chatty'), plugin_id=OTHER)
chatty_took = time.monotonic() - started
print(json.dumps({'answer': answer, 'took': took, 'gone': gone, 'state': state(),
    'folder': folder_after, 'chatty': chatty, 'chatty_took': chatty_took}))
"#,
    );
    let answer = &result["answer"];
    assert_eq!(answer["state"], "failed");
    assert_eq!(answer["exitCode"], Value::Null);
    assert_eq!(
        answer["output"],
        "started\n\n[install.sh did not finish within 1 seconds and was stopped]\n"
    );
    assert!(result["took"].as_f64().unwrap() < 5.0, "{}", result["took"]);
    assert_eq!(
        result["gone"], true,
        "the child ignoring SIGTERM was killed too"
    );
    assert_eq!(result["state"]["state"], "failed");
    assert_eq!(
        result["folder"],
        json!(["files", "state.json"]),
        "a failed first install keeps its package"
    );
    let chatty = result["chatty"]["output"].as_str().unwrap();
    // The tail may start halfway through a line.
    assert!(
        chatty.contains("chatty\nchatty\n") && chatty.len() <= 4096,
        "{chatty}"
    );
    assert!(
        chatty.ends_with("within 1 seconds and was stopped]\n"),
        "{chatty}"
    );
    assert!(result["chatty_took"].as_f64().unwrap() < 5.0);
}

#[test]
fn a_new_package_upgrades_without_uninstalling_and_the_same_one_is_skipped() {
    let result = run_helper(
        r#"
first = script('echo v1 >> OUT/log', [('uninstall.sh', b'echo un-v1 >> ' + OUT.encode() + b'/log', FILE),
    ('only-v1.txt', b'1', FILE)])
second = script('echo v2 >> OUT/log', [('only-v2.txt', b'2', FILE)])
answers = [install(first), install(first), install(second), install(second)]
# A failed install of the same package is tried again.
failing = script('echo v3 >> OUT/log; exit 1')
answers += [install(failing)['state'], install(failing)['state']]
print(json.dumps({
    'answers': answers, 'log': text(os.path.join(OUT, 'log')),
    'files': sorted(os.listdir(plugin('files'))), 'folder': sorted(os.listdir(plugin())),
    'state': state(), 'second': sha(second), 'failing': sha(failing),
}))
"#,
    );
    let installed = json!({"state": "installed"});
    let skipped = json!({"state": "installed", "skipped": true});
    assert_eq!(
        result["answers"],
        json!([installed, skipped, installed, skipped, "failed", "failed"])
    );
    assert_eq!(
        result["log"], "v1\nv2\nv3\nv3\n",
        "no uninstall.sh on upgrade"
    );
    assert_eq!(result["files"], json!(["install.sh", "only-v2.txt"]));
    assert_eq!(result["folder"], json!(["files", "state.json"]));
    assert_eq!(result["state"]["sha256"], result["failing"]);
    assert_eq!(result["state"]["installedSha256"], result["second"]);
}

#[test]
fn removing_runs_uninstall_sh_if_there_is_one_and_deletes_the_plugin_anyway() {
    let result = run_helper(
        r#"
module.UNINSTALL_SECONDS = 1
uninstall = b'echo "$CM_PLUGIN_NAME $CM_PLUGIN_ID $CM_ACCOUNT_USER $HOME" >> ' + OUT.encode() + b'/log; pwd -P >> ' + OUT.encode() + b'/log'
answers = {}
install(script('true', [('uninstall.sh', uninstall, FILE)]))
files = os.path.realpath(plugin('files'))
answers['clean'] = module.remove(ID, USER)
answers['clean_gone'] = not os.path.exists(plugin())
install(script('true', [('uninstall.sh', b'echo oops; exit 4', FILE)]))
answers['failing'] = module.remove(ID, USER)
answers['failing_gone'] = not os.path.exists(plugin())
install(script('true', [('uninstall.sh', b'echo slow; sleep 60', FILE)]))
answers['slow'] = module.remove(ID, USER)
answers['slow_gone'] = not os.path.exists(plugin())
install(script('true'))
answers['without'] = module.remove(ID, USER)
answers['without_gone'] = not os.path.exists(plugin())
answers['unknown'] = module.remove(OTHER, USER)
answers['left'] = sorted(os.listdir(module.BASE))
answers['log'] = text(os.path.join(OUT, 'log'))
answers['files'] = files
print(json.dumps(answers))
"#,
    );
    let removed = json!({"state": "removed"});
    assert_eq!(result["clean"], removed);
    assert_eq!(
        result["log"],
        format!(
            "cm-report {ID} george /root\n{}\n",
            result["files"].as_str().unwrap()
        )
    );
    assert_eq!(
        result["failing"],
        json!({"state": "uninstallFailed", "exitCode": 4, "output": "oops\n"})
    );
    assert_eq!(result["slow"]["state"], "uninstallFailed");
    assert_eq!(result["slow"]["exitCode"], Value::Null);
    assert!(
        result["slow"]["output"]
            .as_str()
            .unwrap()
            .contains("uninstall.sh did not finish within 1 seconds")
    );
    assert_eq!(result["without"], removed);
    assert_eq!(result["unknown"], removed);
    for key in ["clean_gone", "failing_gone", "slow_gone", "without_gone"] {
        assert_eq!(result[key], true, "{key}");
    }
    assert_eq!(result["left"], json!([".lock"]));
}

#[test]
fn scripts_run_with_umask_022_while_the_helper_keeps_its_own() {
    let result = run_helper(
        r#"
uninstall = 'echo z > OUT/gone.txt; mkdir OUT/gone'.replace('OUT', OUT).encode()
data = script(
    'umask > OUT/umask; echo x > OUT/made.txt; mkdir OUT/made; echo y > here.txt; mkdir here',
    [('uninstall.sh', uninstall, FILE)],
)
def main(arguments, stdin=b''):
    out = io.BytesIO()
    code = module.main(arguments, io.BytesIO(stdin), out)
    return [code, out.getvalue().decode()]
installed = main(['install', ID, 'cm-report', sha(data), USER], data)
files = tree(plugin('files'))
state_mode = oct(stat.S_IMODE(os.stat(plugin('state.json')).st_mode))
removed = main(['remove', ID, USER])
print(json.dumps({'installed': installed, 'removed': removed, 'out': tree(OUT),
    'umask': text(os.path.join(OUT, 'umask')).strip(), 'files': files,
    'state_mode': state_mode, 'helper': oct(os.umask(0o022))}))
"#,
    );
    assert_eq!(
        result["installed"],
        json!([0, "{\"state\":\"installed\"}\n"])
    );
    assert_eq!(result["removed"], json!([0, "{\"state\":\"removed\"}\n"]));
    assert_eq!(result["umask"], "0022");
    assert_eq!(
        result["out"],
        json!({
            "umask": "0o644",
            "made.txt": "0o644",
            "made": "0o755",
            "gone.txt": "0o644",
            "gone": "0o755",
        }),
        "what install.sh and uninstall.sh create is readable by everyone"
    );
    assert_eq!(result["files"]["here.txt"], "0o644");
    assert_eq!(result["files"]["here"], "0o755");
    assert_eq!(result["state_mode"], "0o600");
    assert_eq!(
        result["helper"], "0o77",
        "the helper's own umask stays tight"
    );
}

#[test]
fn a_failed_first_install_keeps_its_package_so_a_removal_runs_its_uninstall_sh() {
    let result = run_helper(
        r#"
def uninstall(tag):
    return ('echo "%s $CM_PLUGIN_SHA256" >> OUT/log' % tag).replace('OUT', OUT).encode()
def look():
    return {'folder': sorted(os.listdir(plugin())), 'files': sorted(os.listdir(plugin('files'))),
        'state': state()}
first = script('echo half > OUT/half; exit 5', [('uninstall.sh', uninstall('first'), FILE)])
answers = {'first': install(first), 'after_first': look(), 'status': module.status()}
# Nothing installed before this one either, so it takes the failed one's place.
second = script('exit 6', [('uninstall.sh', uninstall('second'), FILE), ('only-second.txt', b'2', FILE)])
answers['second'] = install(second)
answers['after_second'] = look()
answers['removed'] = module.remove(ID, USER)
answers['gone'] = not os.path.exists(plugin())
# With a version that installed, a failed upgrade leaves that one to uninstall.
good = script('true', [('uninstall.sh', uninstall('good'), FILE)])
bad = script('exit 1', [('uninstall.sh', uninstall('bad'), FILE)])
install(good, plugin_id=OTHER)
answers['upgrade'] = install(bad, plugin_id=OTHER)
answers['upgrade_removed'] = module.remove(OTHER, USER)
answers['log'] = text(os.path.join(OUT, 'log'))
answers['shas'] = {'first': sha(first), 'second': sha(second), 'good': sha(good)}
print(json.dumps(answers))
"#,
    );
    let shas = &result["shas"];
    assert_eq!(result["first"]["state"], "failed");
    assert_eq!(result["first"]["exitCode"], 5);
    let after = &result["after_first"];
    assert_eq!(after["folder"], json!(["files", "state.json"]));
    assert_eq!(after["files"], json!(["install.sh", "uninstall.sh"]));
    assert_eq!(after["state"]["state"], "failed");
    assert_eq!(after["state"]["sha256"], shas["first"]);
    assert_eq!(after["state"]["installedSha256"], Value::Null);

    let listed = parse_status(&result["status"].to_string()).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].state, PluginState::Failed);
    assert_eq!(listed[0].sha256, shas["first"].as_str().unwrap());
    assert_eq!(listed[0].exit_code, Some(5));

    assert_eq!(result["second"]["exitCode"], 6);
    let after = &result["after_second"];
    assert_eq!(after["folder"], json!(["files", "state.json"]));
    assert_eq!(
        after["files"],
        json!(["install.sh", "only-second.txt", "uninstall.sh"])
    );
    assert_eq!(after["state"]["sha256"], shas["second"]);
    assert_eq!(after["state"]["installedSha256"], Value::Null);
    assert_eq!(result["removed"], json!({"state": "removed"}));
    assert_eq!(result["gone"], true);

    assert_eq!(result["upgrade"]["state"], "failed");
    assert_eq!(result["upgrade_removed"], json!({"state": "removed"}));
    assert_eq!(
        result["log"],
        format!(
            "second {}\ngood {}\n",
            shas["second"].as_str().unwrap(),
            shas["good"].as_str().unwrap()
        )
    );
}

#[test]
fn what_a_script_leaves_running_in_its_group_is_ended_when_it_exits() {
    let result = run_helper(
        r#"
def gone(name):
    pid = int(text(os.path.join(OUT, name)))
    for _ in range(50):
        try:
            os.kill(pid, 0)
        except ProcessLookupError:
            return True
        time.sleep(0.1)
    return False
failing = script(
    "sh -c 'trap \"\" TERM; echo $$ > OUT/stubborn; exec sleep 60' &\n"
    "sleep 60 & echo $! > OUT/plain\n"
    "while [ ! -s OUT/stubborn ]; do sleep 0.05; done\n"
    "echo bye; exit 3"
)
started = time.monotonic()
answer = install(failing)
took = time.monotonic() - started
succeeded = install(script('sleep 60 & echo $! > OUT/after_success'), plugin_id=OTHER)
print(json.dumps({'answer': answer, 'took': took, 'succeeded': succeeded,
    'stubborn': gone('stubborn'), 'plain': gone('plain'), 'after_success': gone('after_success')}))
"#,
    );
    assert_eq!(
        result["answer"],
        json!({"state": "failed", "exitCode": 3, "output": "bye\n"})
    );
    assert_eq!(result["succeeded"], json!({"state": "installed"}));
    let took = result["took"].as_f64().unwrap();
    assert!((0.4..5.0).contains(&took), "a grace, then SIGKILL: {took}");
    for key in ["stubborn", "plain", "after_success"] {
        assert_eq!(result[key], true, "{key} was left running");
    }
}

#[test]
fn deleting_never_goes_into_another_mount() {
    let result = run_helper(
        r#"
data = script('mkdir -p mnt/inner; echo keep > mnt/inner/keep.txt; echo keep > mnt/keep.txt')
install(data)
install(data, plugin_id=OTHER)
real = module.mount_of
def mount(path):
    # What a bind mount looks like without root: the same file system, but everything
    # from `path` down on another mount.
    inodes = {os.lstat(path).st_ino}
    for top, folders, files in os.walk(path):
        inodes.update(os.lstat(os.path.join(top, name)).st_ino for name in folders + files)
    module.mount_of = lambda descriptor: 2 if os.fstat(descriptor).st_ino in inodes else 1
answers = {}
mount(plugin('files', 'mnt'))
answers['inside'] = refusal(lambda: module.remove(ID, USER))
answers['inside_kept'] = tree(plugin('files', 'mnt'))
answers['inside_left'] = sorted(os.listdir(plugin()))
answers['inside_listed'] = ID in [record['id'] for record in module.status()]
mount(plugin())
before = tree(plugin())
answers['top'] = refusal(lambda: module.remove(ID, USER))
answers['top_unchanged'] = tree(plugin()) == before
module.mount_of = lambda descriptor: 1
answers['unmounted'] = module.remove(ID, USER)
answers['gone'] = not os.path.exists(plugin())
# Linux's fdinfo, in a stand-in folder: the mount id is read from it, and on Linux nothing
# is deleted without it.
module.mount_of = real
module.FDINFO = os.path.join(folder, 'fdinfo')
os.mkdir(module.FDINFO)
probe = os.open(folder, os.O_RDONLY)
info = os.path.join(module.FDINFO, str(probe))
with open(info, 'w') as file:
    file.write('pos:\t0\nflags:\t02200000\nmnt_id:\t29\nino:\t1234\n')
answers['parsed'] = module.mount_of(probe)
os.unlink(info)
module.NEEDS_MOUNT_IDS = False
answers['elsewhere'] = module.mount_of(probe)
module.NEEDS_MOUNT_IDS = True
answers['unknown'] = refusal(lambda: module.mount_of(probe))
answers['unknown_remove'] = refusal(lambda: module.remove(OTHER, USER))
answers['unknown_kept'] = sorted(os.listdir(os.path.join(module.BASE, OTHER)))
os.close(probe)
print(json.dumps(answers))
"#,
    );
    assert_eq!(result["inside"], "another mount inside");
    assert_eq!(
        result["inside_kept"],
        json!({"inner": "0o755", "inner/keep.txt": "0o644", "keep.txt": "0o644"})
    );
    assert_eq!(
        result["inside_left"],
        json!(["files", "state.json"]),
        "the record stays to list the plugin"
    );
    assert_eq!(result["inside_listed"], true);
    assert_eq!(result["top"], "another mount inside");
    assert_eq!(result["top_unchanged"], true);
    assert_eq!(result["unmounted"], json!({"state": "removed"}));
    assert_eq!(result["gone"], true);
    assert_eq!(result["parsed"], 29);
    assert_eq!(result["elsewhere"], Value::Null);
    assert_eq!(result["unknown"], "mount unknown");
    assert_eq!(result["unknown_remove"], "mount unknown");
    assert_eq!(result["unknown_kept"], json!(["files", "state.json"]));
}

#[test]
fn a_package_compressed_on_a_mac_installs_without_its_macosx_folder() {
    let result = run_helper(
        r#"
# The shape of `ditto -c -k --sequesterRsrc --keepParent probe probe.zip`, plus one
# AppleDouble file outside __MACOSX/, which is an ordinary file.
data = mac_package([
    ('probe/', b'', DIR),
    ('probe/uninstall.sh', b'true', FILE),
    ('__MACOSX/', b'', DIR),
    ('__MACOSX/probe/', b'', DIR),
    ('__MACOSX/probe/._uninstall.sh', APPLE_DOUBLE, FILE),
    ('probe/install.sh', b'echo ran', FILE),
    ('__MACOSX/probe/._install.sh', APPLE_DOUBLE, FILE),
    ('probe/lib/', b'', DIR),
    ('probe/lib/file.txt', b'hello', FILE),
    ('probe/lib/._file.txt', APPLE_DOUBLE, FILE),
    ('__MACOSX/probe/lib/', b'', DIR),
    ('__MACOSX/probe/lib/._file.txt', APPLE_DOUBLE, FILE),
    ('__MACOSX/probe/._lib', APPLE_DOUBLE, FILE),
])
shape = sorted({(info.flag_bits & 0x8, info.compress_type, info.is_dir())
    for info in zipfile.ZipFile(io.BytesIO(data)).infolist()})
answer = install(data)
at_root = mac_package([('install.sh', b'true', FILE), ('__MACOSX/', b'', DIR),
    ('__MACOSX/._install.sh', APPLE_DOUBLE, FILE)])
print(json.dumps({'shape': shape, 'answer': answer, 'state': state(),
    'tree': tree(plugin('files')), 'at_root': install(at_root, plugin_id=OTHER),
    'at_root_files': sorted(os.listdir(os.path.join(module.BASE, OTHER, 'files')))}))
"#,
    );
    assert_eq!(
        result["shape"],
        json!([[0, 0, true], [8, 8, false]]),
        "folders stored, files deflated with a descriptor"
    );
    assert_eq!(result["answer"], json!({"state": "installed"}));
    assert_eq!(result["state"]["output"], "ran\n");
    assert_eq!(
        result["tree"],
        json!({
            "install.sh": "0o644",
            "uninstall.sh": "0o644",
            "lib": "0o755",
            "lib/file.txt": "0o644",
            "lib/._file.txt": "0o644",
        })
    );
    assert_eq!(result["at_root"], json!({"state": "installed"}));
    assert_eq!(result["at_root_files"], json!(["install.sh"]));
}

#[test]
fn packages_that_break_a_rule_are_refused_before_anything_is_written() {
    let result = run_helper(
        r#"
ok = ('install.sh', b'true', FILE)
def with_nul():
    out = io.BytesIO()
    with zipfile.ZipFile(out, 'w') as archive:
        archive.writestr('install.sh', b'true')
        info = zipfile.ZipInfo('evil')
        info.filename = 'evil\x00.txt'
        archive.writestr(info, b'x')
    return out.getvalue()
many = [ok] + [('f%d' % index, b'', FILE) for index in range(module.MAX_ENTRIES)]
cases = {
    'absolute': package([ok, ('/etc/cron.d/evil', b'x', FILE)]),
    'dot_dot': package([ok, ('docs/../../escape', b'x', FILE)]),
    'dot_dot_top': package([('pkg/install.sh', b'true', FILE), ('pkg/../escape', b'x', FILE)]),
    'backslash': package([ok, ('..\\escape', b'x', FILE)]),
    'nul': with_nul(),
    'link': package([ok, ('link', b'/etc/passwd', stat.S_IFLNK | 0o777)]),
    'link_folder': package([ok, ('dir', b'/etc', stat.S_IFLNK | 0o777), ('dir/passwd', b'x', FILE)]),
    'fifo': package([ok, ('fifo', b'', stat.S_IFIFO | 0o644)]),
    'device': package([ok, ('disk', b'', stat.S_IFBLK | 0o644)]),
    'folder_as_file': package([ok, ('dir/', b'', FILE)]),
    'file_as_folder': package([ok, ('file', b'x', DIR)]),
    'duplicate': package([ok, ('install.sh', b'rm -rf /', FILE)]),
    'duplicate_normalized': package([ok, ('a/b', b'1', FILE), ('a//./b', b'2', FILE)]),
    'in_the_way': package([ok, ('a', b'1', FILE), ('a/b', b'2', FILE)]),
    'no_install': package([('setup.sh', b'true', FILE)]),
    'install_too_deep': package([('a/b/install.sh', b'true', FILE)]),
    'two_folders': package([('a/install.sh', b'true', FILE), ('b/x', b'x', FILE)]),
    'install_is_folder': package([('install.sh/', b'', DIR), ('x', b'', FILE)]),
    'too_many': package(many),
    'too_large': package([ok, ('big', b'\0' * (module.MAX_UNPACKED + 1), FILE)]),
    'together_too_large': package([ok, ('big1', b'\0' * (module.MAX_UNPACKED // 2), FILE),
        ('big2', b'\0' * (module.MAX_UNPACKED // 2), FILE)]),
    'long_name': package([ok, ('n' * 256, b'', FILE)]),
    'not_a_zip': b'PK\x03\x04 not really',
    'mac_dot_dot': mac_package([('pkg/install.sh', b'true', FILE), ('__MACOSX/../escape', b'x', FILE)]),
    'mac_link': mac_package([('pkg/install.sh', b'true', FILE),
        ('__MACOSX/pkg/._x', b'/etc', stat.S_IFLNK | 0o777)]),
    'mac_duplicate': mac_package([('pkg/install.sh', b'true', FILE),
        ('__MACOSX/pkg/._install.sh', APPLE_DOUBLE, FILE),
        ('__MACOSX//pkg/._install.sh', APPLE_DOUBLE, FILE)]),
    'mac_too_large': mac_package([('pkg/install.sh', b'true', FILE),
        ('__MACOSX/pkg/._big', b'\0' * (module.MAX_UNPACKED + 1), FILE)]),
    'install_only_in_mac': mac_package([('__MACOSX/install.sh', b'true', FILE)]),
    'apple_double_beside': mac_package([('pkg/install.sh', b'true', FILE), ('._pkg', APPLE_DOUBLE, FILE)]),
}
stored = io.BytesIO()
with zipfile.ZipFile(stored, 'w', zipfile.ZIP_STORED) as archive:
    archive.writestr('install.sh', b'true')
    archive.writestr('data', b'hello hello hello hello')
corrupt = bytearray(stored.getvalue())
corrupt[corrupt.index(b'hello')] ^= 0xff
cases['corrupt'] = bytes(corrupt)
stored = io.BytesIO()
with zipfile.ZipFile(stored, 'w', zipfile.ZIP_STORED) as archive:
    archive.writestr('install.sh', b'true')
    archive.writestr('__MACOSX/._install.sh', b'hello hello hello hello')
corrupt = bytearray(stored.getvalue())
corrupt[corrupt.index(b'hello')] ^= 0xff
cases['corrupt_mac'] = bytes(corrupt)
before = tree(folder)
refusals = {name: refusal(lambda data=data: install(data)) for name, data in cases.items()}
good = package([ok])
refusals['sha256_mismatch'] = refusal(lambda: module.install(ID, 'cm-report', '0' * 64, USER, good))
refusals['bad_id'] = refusal(lambda: module.install('../../etc', 'cm-report', sha(good), USER, good))
refusals['bad_name'] = refusal(lambda: module.install(ID, 'Bad Name', sha(good), USER, good))
refusals['bad_sha'] = refusal(lambda: module.install(ID, 'cm-report', 'A' * 64, USER, good))
refusals['bad_user'] = refusal(lambda: module.install(ID, 'cm-report', sha(good), 'x;id', good))
refusals['bad_remove'] = refusal(lambda: module.remove('/', USER))
module.MAX_ZIP = len(good) - 1
refusals['zip_too_large'] = refusal(lambda: install(good))
print(json.dumps({'refusals': refusals, 'unchanged': tree(folder) == before,
    'base': os.path.exists(module.BASE)}))
"#,
    );
    let refusals = result["refusals"].as_object().unwrap();
    let expected = [
        ("absolute", "path"),
        ("dot_dot", "path"),
        ("dot_dot_top", "path"),
        ("backslash", "path"),
        ("nul", "ambiguous name"),
        ("link", "link"),
        ("link_folder", "link"),
        ("fifo", "special file"),
        ("device", "special file"),
        ("folder_as_file", "ambiguous entry"),
        ("file_as_folder", "ambiguous entry"),
        ("duplicate", "duplicate"),
        ("duplicate_normalized", "duplicate"),
        ("in_the_way", "path conflict"),
        ("no_install", "no install.sh"),
        ("install_too_deep", "no install.sh"),
        ("two_folders", "no install.sh"),
        ("install_is_folder", "no install.sh"),
        ("too_many", "too many entries"),
        ("too_large", "too large"),
        ("together_too_large", "too large"),
        ("long_name", "path"),
        ("not_a_zip", "not a zip"),
        ("corrupt", "corrupt or unsupported entry"),
        ("mac_dot_dot", "path"),
        ("mac_link", "link"),
        ("mac_duplicate", "duplicate"),
        ("mac_too_large", "too large"),
        ("install_only_in_mac", "no install.sh"),
        ("apple_double_beside", "no install.sh"),
        ("corrupt_mac", "corrupt or unsupported entry"),
        ("sha256_mismatch", "sha256 mismatch"),
        ("bad_id", "id"),
        ("bad_name", "name"),
        ("bad_sha", "sha256"),
        ("bad_user", "user"),
        ("bad_remove", "id"),
        ("zip_too_large", "package too large"),
    ];
    for (case, why) in expected {
        assert_eq!(refusals[case], why, "{case}");
    }
    assert_eq!(result["unchanged"], true, "nothing was written anywhere");
    assert_eq!(result["base"], false);
}

#[test]
fn names_that_are_not_utf8_are_refused_and_utf8_without_the_flag_is_read_as_utf8() {
    let result = run_helper(
        r#"
def raw_name(name):
    # A placeholder of the same length, swapped for the raw bytes afterwards, so the archive
    # stays consistent and has no UTF-8 flag.
    placeholder = b'q' * len(name)
    out = io.BytesIO()
    with zipfile.ZipFile(out, 'w') as archive:
        archive.writestr('install.sh', b'true')
        archive.writestr(placeholder.decode(), b'x')
    return out.getvalue().replace(placeholder, name)
bad = raw_name(b'caf\xe9-latin1')
good = raw_name(b'caf\xc3\xa9-utf8')
print(json.dumps({'bad': refusal(lambda: install(bad)), 'good': install(good),
    'files': sorted(os.listdir(plugin('files')))}))
"#,
    );
    assert_eq!(result["bad"], "name is not UTF-8");
    assert_eq!(result["good"], json!({"state": "installed"}));
    assert_eq!(result["files"], json!(["caf\u{e9}-utf8", "install.sh"]));
}

#[test]
fn links_planted_in_the_plugin_folder_are_not_followed() {
    let result = run_helper(
        r#"
outside = os.path.join(folder, 'outside')
os.mkdir(outside)
data = script('echo ran > here.txt', [('etc/passwd', b'evil', FILE)])
os.makedirs(plugin(), 0o700)
os.chmod(module.BASE, 0o700)
os.symlink(outside, plugin('.new-' + sha(data)))
os.symlink(outside, plugin('.old-0123456789abcdef'))
answer = install(data)
print(json.dumps({'answer': answer, 'outside': sorted(os.listdir(outside)),
    'files': sorted(os.listdir(plugin('files'))), 'folder': sorted(os.listdir(plugin()))}))
"#,
    );
    assert_eq!(result["answer"], json!({"state": "installed"}));
    assert_eq!(result["outside"], json!([]));
    assert_eq!(result["files"], json!(["etc", "here.txt", "install.sh"]));
    assert_eq!(result["folder"], json!(["files", "state.json"]));
}

#[test]
fn a_base_others_can_change_or_reach_through_a_link_is_refused() {
    let result = run_helper(
        r#"
data = script('true')
os.makedirs(module.BASE)
os.chmod(module.BASE, 0o777)
writable = refusal(lambda: install(data)), refusal(module.status), refusal(lambda: module.remove(ID, USER))
os.chmod(module.BASE, 0o755)
tightened = install(data), oct(stat.S_IMODE(os.stat(module.BASE).st_mode))
real = os.path.join(folder, 'real-cm')
os.rename(os.path.dirname(module.BASE), real)
os.symlink(real, os.path.dirname(module.BASE))
linked = refusal(lambda: install(data)), refusal(module.status)
print(json.dumps({'writable': writable, 'tightened': tightened, 'linked': linked}))
"#,
    );
    assert_eq!(
        result["writable"],
        json!(["unsafe folder", "unsafe folder", "unsafe folder"])
    );
    assert_eq!(
        result["tightened"],
        json!([{"state": "installed"}, "0o700"])
    );
    assert_eq!(result["linked"], json!(["unsafe folder", "unsafe folder"]));
}

#[test]
fn status_lists_every_well_formed_record_and_ignores_the_rest() {
    let result = run_helper(
        r#"
empty = module.status()
install(script('echo one'))
install(script('echo two; exit 2'), plugin_id=OTHER, name='other')
for name in ('not-a-plugin', '11111111-1111-4111-8111-111111111111',
        '22222222-2222-4222-8222-222222222222', '33333333-3333-4333-8333-333333333333'):
    os.mkdir(os.path.join(module.BASE, name), 0o700)
# Unreadable state, a link, and a record of another plugin.
with open(os.path.join(module.BASE, '11111111-1111-4111-8111-111111111111', 'state.json'), 'w') as f:
    f.write('{not json')
os.symlink(plugin('state.json'), os.path.join(module.BASE, '22222222-2222-4222-8222-222222222222', 'state.json'))
with open(os.path.join(module.BASE, '33333333-3333-4333-8333-333333333333', 'state.json'), 'w') as f:
    f.write(text(plugin('state.json')))
out = io.BytesIO()
code = module.main(['status'], io.BytesIO(), out)
print(json.dumps({'empty': empty, 'code': code, 'answer': out.getvalue().decode()}))
"#,
    );
    assert_eq!(result["empty"], json!([]));
    assert_eq!(result["code"], 0);
    let answer = result["answer"].as_str().unwrap();
    assert_eq!(answer.lines().count(), 1);
    let plugins = parse_status(answer).unwrap();
    assert_eq!(plugins.len(), 2, "{plugins:?}");
    assert_eq!(plugins[0].id.to_string(), ID);
    assert_eq!(plugins[0].name, "cm-report");
    assert_eq!(plugins[0].state, PluginState::Installed);
    assert_eq!(plugins[0].exit_code, Some(0));
    assert_eq!(plugins[0].output, "one\n");
    assert_eq!(plugins[1].name, "other");
    assert_eq!(plugins[1].state, PluginState::Failed);
    assert_eq!(plugins[1].exit_code, Some(2));
    assert_eq!(plugins[1].output, "two\n");
}

#[test]
fn the_helper_answers_one_line_and_refuses_what_it_does_not_know() {
    let result = run_helper(
        r#"
data = script('echo hi')
def main(arguments, stdin=b''):
    out = io.BytesIO()
    code = module.main(arguments, io.BytesIO(stdin), out)
    return [code, out.getvalue().decode()]
answers = {
    'install': main(['install', ID, 'cm-report', sha(data), USER], data),
    'remove': main(['remove', ID, USER]),
    'unknown': main(['upgrade', ID]),
    'none': main([]),
    'extra': main(['status', 'now']),
    'missing': main(['install', ID, 'cm-report', sha(data)], data),
    'bad': main(['install', ID, '-rf', sha(data), USER], data),
}
module.OWNER = (0, 0)
answers['not_root'] = main(['status']) if os.geteuid() != 0 else [3, '']
print(json.dumps(answers))
"#,
    );
    assert_eq!(result["install"], json!([0, "{\"state\":\"installed\"}\n"]));
    assert_eq!(result["remove"], json!([0, "{\"state\":\"removed\"}\n"]));
    for refused in ["unknown", "none", "extra", "missing", "bad", "not_root"] {
        assert_eq!(result[refused], json!([3, ""]), "{refused}");
    }
}

#[test]
fn the_helper_takes_nothing_from_its_environment() {
    for line in [
        "BASE = \"/var/lib/cm/plugins\"\n",
        "OWNER = (0, 0)\n",
        "MAX_ZIP = 16 << 20\n",
        "MAX_ENTRIES = 1000\n",
        "MAX_UNPACKED = 64 << 20\n",
        "OUTPUT_TAIL = 4096\n",
        "INSTALL_SECONDS = 300\n",
        "UNINSTALL_SECONDS = 120\n",
        "SCRIPT_UMASK = 0o022\n",
        "FDINFO = \"/proc/self/fdinfo\"\n",
    ] {
        assert!(HELPER.contains(line), "{line}");
    }
    for word in [
        "os.environ",
        "getenv",
        "putenv",
        "shell=True",
        "os.system",
        "tempfile",
    ] {
        assert!(!HELPER.contains(word), "{word}");
    }
}

#[test]
fn the_command_runs_the_helper_isolated_with_quoted_arguments() {
    let install = command(
        "install",
        &[
            ID.to_owned(),
            "cm-report".to_owned(),
            "ab".repeat(32),
            "george".to_owned(),
        ],
    );
    assert!(
        install.starts_with("# cm-plugins: install\n/usr/bin/python3 -I -S -c '\"\"\"Receiver")
    );
    assert!(install.ends_with(&format!(
        "' install '{ID}' 'cm-report' '{}' 'george'",
        "ab".repeat(32)
    )));
    assert!(!install.contains("sudo"), "RunOpts adds sudo");
    assert!(HELPER.len() < 100 * 1024, "fits in one argument");
    assert_eq!(
        command("status", &[]),
        format!(
            "# cm-plugins: status\n/usr/bin/python3 -I -S -c {} status",
            cm_guest::quote(HELPER)
        )
    );
}

#[test]
fn answers_map_to_outcomes() {
    let installed: Option<InstallAnswer> = first_line("{\"state\":\"installed\"}\n");
    assert!(matches!(
        installed,
        Some(InstallAnswer::Installed { skipped: false })
    ));
    let skipped: Option<InstallAnswer> = first_line("{\"state\":\"installed\",\"skipped\":true}\n");
    assert!(matches!(
        skipped,
        Some(InstallAnswer::Installed { skipped: true })
    ));
    let failed: Option<InstallAnswer> =
        first_line("{\"state\":\"failed\",\"exitCode\":null,\"output\":\"slow\"}\n");
    assert!(matches!(
        failed,
        Some(InstallAnswer::Failed { exit_code: None, output }) if output == "slow"
    ));
    let removed: Option<RemoveAnswer> = first_line("{\"state\":\"removed\"}");
    assert!(matches!(removed, Some(RemoveAnswer::Removed)));
    let failing: Option<RemoveAnswer> =
        first_line("{\"state\":\"uninstallFailed\",\"exitCode\":4,\"output\":\"oops\\n\"}");
    assert!(matches!(
        failing,
        Some(RemoveAnswer::UninstallFailed { exit_code: Some(4), output }) if output == "oops\n"
    ));
    for bad in [
        "",
        "not json",
        "{\"state\":\"maybe\"}",
        "{\"state\":\"failed\"}",
    ] {
        assert!(first_line::<InstallAnswer>(bad).is_none(), "{bad}");
    }

    let record = |name: &str, sha256: &str, state: &str| {
        json!({"id": ID, "name": name, "sha256": sha256, "state": state, "exitCode": 0,
            "at": "2026-11-15T00:00:00Z", "output": ""})
    };
    let answer = Value::Array(vec![
        record("good", &"a".repeat(64), "installed"),
        record("Bad", &"a".repeat(64), "installed"),
        record("good", "short", "installed"),
        record("good", &"a".repeat(64), "installing"),
        json!("not a record"),
    ]);
    let plugins = parse_status(&answer.to_string()).unwrap();
    assert_eq!(plugins.len(), 1);
    assert_eq!(plugins[0].name, "good");
    assert_eq!(parse_status("{}"), None);
    assert_eq!(parse_status(""), None);
}

#[test]
fn names_hashes_and_users_are_checked_as_the_contract_says() {
    for good in ["cm-report", "a", "0", "a.b_c-d", &"a".repeat(64)] {
        assert!(is_name(good), "{good}");
    }
    for bad in [
        "",
        "-a",
        ".a",
        "_a",
        "A",
        "a b",
        "a/b",
        "ä",
        &"a".repeat(65),
    ] {
        assert!(!is_name(bad), "{bad}");
    }
    assert!(is_sha256(&"0123456789abcdef".repeat(4)));
    for bad in ["", &"A".repeat(64), &"a".repeat(63), &"g".repeat(64)] {
        assert!(!is_sha256(bad), "{bad}");
    }
    for good in ["george", "_svc", "u-1", &"a".repeat(32)] {
        assert!(is_user(good), "{good}");
    }
    for bad in ["", "1abc", "George", "a b", "a;b", &"a".repeat(33)] {
        assert!(!is_user(bad), "{bad}");
    }
}

#[tokio::test]
async fn packages_are_checked_on_this_computer_first() {
    let zip = Bytes::from_static(b"PK not checked here");
    let package = |name: &str, sha256: String, zip: Bytes| PluginPackage {
        id: Uuid::nil(),
        name: name.to_owned(),
        sha256,
        zip,
    };
    let digest = hex(&Sha256::digest(&zip));
    assert!(
        check(&package("cm-report", digest.clone(), zip.clone()))
            .await
            .is_ok()
    );
    for (plugin, why) in [
        (package("Bad", digest.clone(), zip.clone()), "name"),
        (
            package("cm-report", digest.to_uppercase(), zip.clone()),
            "sha256",
        ),
        (
            package("cm-report", "0".repeat(64), zip.clone()),
            "sha256 mismatch",
        ),
        (
            package("cm-report", digest, Bytes::from(vec![0u8; MAX_ZIP + 1])),
            "package too large",
        ),
    ] {
        let error = check(&plugin).await.unwrap_err();
        assert!(
            matches!(error, InstanceError::InvalidPlugin(found) if found == why),
            "{why}: {error:?}"
        );
    }
}
