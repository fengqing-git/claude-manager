//! The mount script itself, run by a real shell. Commands that need root have stand-ins:
//! mounting the view over the disk's folder switches a link from one to the other.

use std::process::Command;

use super::*;

/// A fake home, Linux disk and view, and `mount()`, which runs the script at a boot where the
/// view is not mounted yet.
const HARNESS: &str = r#"
import json, os, shutil, subprocess, sys
root = sys.argv[1]
claude, disk, view = root + '/home/.claude', root + '/disk', root + '/share/conversations'
place, marker = claude + '/projects', claude + '/.cm-conversations-migrated'
report = claude + '/.cm-conversations-migration.json'
for folder in (claude + '/sessions', disk, view, root + '/bin', root + '/proc'):
    os.makedirs(folder)

def program(path, text):
    with open(path, 'w') as stream: stream.write('#!/bin/sh\n' + text)
    os.chmod(path, 0o755)

program(root + '/bin/install', 'for path; do :; done\nexec mkdir -p "$path"\n')
program(root + '/bin/runuser', 'shift 3\nexec "$@"\n')
program(root + '/bin/timeout', 'shift 3\nexec "$@"\n')
program(root + '/bin/setsid', 'shift\nexec "$@"\n')
for name in ('chown', 'flock', 'umount'): program(root + '/bin/' + name, 'exit 0\n')
program(root + '/bin/mountpoint', 'exit 1\n')
program(root + '/bin/mount', '''
[ "$1" = --bind ] || exit 0
if [ "$3" = "$PLACE" ]; then
    [ ! -e "$ROOT/just-before" ] || . "$ROOT/just-before"
    ln -sfn "$2" "$3"
    [ ! -e "$ROOT/just-after" ] || . "$ROOT/just-after"
else
    ln -sfn "$ROOT/disk" "$3/projects"
fi
''')

def boot():
    "Linux as it starts: the disk's own folder is what is there."
    if os.path.lexists(place): os.unlink(place)
    os.symlink(disk, place)
    shutil.rmtree(root + '/run', ignore_errors=True)

def mount():
    done = subprocess.run(
        ['/bin/sh', root + '/mount.sh'], capture_output=True, text=True,
        env=dict(os.environ, PATH=root + '/bin:' + os.environ['PATH'], ROOT=root, PLACE=place))
    return done.returncode, done.stderr

def is_mounted(): return os.path.realpath(place) == os.path.realpath(view)

def session(number): return '%08d-0000-4000-8000-000000000000' % number

def talk(number, first, last, after=None):
    "What conversation `number` says from its `first` to its `last` line, each going on from the one before."
    said = []
    for line in range(first, last + 1):
        parent = after or ('%d-%d' % (number, line - 1) if line > 1 else None)
        said.append(json.dumps({'type': 'user', 'uuid': '%d-%d' % (number, line), 'parentUuid': parent,
                                'sessionId': session(number), 'message': 'line %d' % line}))
        after = None
    return ''.join(line + '\n' for line in said).encode()

def record(number, project='-work'): return project + '/' + session(number) + '.jsonl'

def put(base, path, data, when):
    os.makedirs(os.path.dirname(base + '/' + path), exist_ok=True)
    with open(base + '/' + path, 'wb') as stream: stream.write(data)
    os.utime(base + '/' + path, (when, when))

def get(base, path):
    with open(base + '/' + path, 'rb') as stream: return stream.read()

def when(base, path): return int(os.stat(base + '/' + path).st_mtime)

def everything(base):
    "Every file below `base` with what it says and its time."
    found = {}
    for folder, _, names in os.walk(base):
        for name in names:
            path = os.path.relpath(os.path.join(folder, name), base)
            found[path] = (get(base, path), when(base, path))
    return found

def older_marker(when, **counts):
    "The marker as versions before this one wrote it."
    state = dict(seen=0, copied=0, present=0, skipped=0, diverged=0, failed=0, complete=True)
    with open(marker, 'w') as stream: json.dump({**state, **counts}, stream)
    os.utime(marker, (when, when))

def said_in_report():
    with open(report) as stream: return json.load(stream)

boot()
"#;

fn replay(scenario: &str) {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let root = std::fs::canonicalize(scratch.path()).expect("the scratch folder");
    let inside = |path: &str| format!("{}/{path}", root.to_str().expect("a UTF-8 path"));
    let desired = DesiredMounts {
        root: ShareRoot {
            path: inside("share"),
            ..ShareRoot::default()
        },
        owner: MountOwner {
            uid: 501,
            user: "zoe".into(),
            home: inside("home"),
        },
        binds: Vec::new(),
        sessions_key: Some(CONVERSATIONS_KEY.into()),
        session_files: Vec::new(),
    };
    let mountinfo = format!(
        "22 1 254:1 / / rw,relatime shared:1 - ext4 /dev/vda1 rw\n61 22 0:52 / {} rw,relatime shared:30 - virtiofs cm rw\n",
        inside("share")
    );
    let script = plan(&desired, &mountinfo)
        .expect("a valid plan")
        .expect("the view has to be mounted")
        .replace("/run/cm-conversations", &inside("run"))
        .replace(crate::assets::CONVERSATIONS_MIGRATE, &inside("helper"));
    std::fs::write(inside("mount.sh"), script).expect("the mount script");
    let helper = include_str!("../../assets/cm-conversations-migrate")
        .replace("PROC = '/proc'", &format!("PROC = '{}'", inside("proc")));
    std::fs::write(inside("helper"), helper).expect("the helper");
    let output = Command::new("python3")
        .arg("-c")
        .arg(format!("{HARNESS}{scenario}"))
        .arg(&root)
        .output()
        .expect("Python runs the scenario");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn conversations_of_a_day_without_the_view_come_back_with_it() {
    replay(
        r#"
put(disk, record(1), talk(1, 1, 3), 1000)
put(view, record(1), talk(1, 1, 5), 1500)
put(disk, record(2), talk(2, 1, 3), 1000)
older_marker(2000, seen=3, copied=2)
# Conversation 2 was deleted from the view since. Then came a day on which the view was not there.
day = {
    record(3): (talk(3, 1, 4), 3000),
    record(4): (talk(4, 1, 2), 3100),
    record(5, '-other'): (talk(5, 1, 9), 3200),
    record(6): (talk(6, 1, 3), 3300),
    '-work/' + session(6) + '/subagents/agent-1.jsonl': (talk(60, 1, 2), 3250),
}
for path, (data, time) in day.items(): put(disk, path, data, time)

code, said = mount()
assert code == 0 and is_mounted(), said
expected = {**day, record(1): (talk(1, 1, 5), 1500)}
assert everything(view) == expected, everything(view)
told = said_in_report()
assert told['complete'] and told['waiting'] == 0 and told['copied'] == 5 and told['present'] == 0, told

# Neither another boot nor a conversation deleted since brings anything back.
os.unlink(view + '/' + record(4))
del expected[record(4)]
for _ in range(2):
    boot()
    code, said = mount()
    assert code == 0 and is_mounted(), said
    assert everything(view) == expected, everything(view)
"#,
    );
}

#[test]
fn a_marker_that_saw_nothing_hides_no_conversation() {
    // An account that arrived with a marker made before it had any conversation, and that
    // earlier versions already started twice with the view over the disk's conversations.
    replay(
        r#"
day = {record(number): (talk(number, 1, 3 + number), 100000 + number) for number in range(1, 6)}
for marked in (100000 - 86400, 100000 + 86400):
    boot()
    shutil.rmtree(disk); shutil.rmtree(view); os.makedirs(disk); os.makedirs(view)
    older_marker(marked)
    for path, (data, time) in day.items(): put(disk, path, data, time)
    new = {record(number): (b'{"type":"mode","mode":"normal"}\n', 200000 + number) for number in (7, 8)}
    for path, (data, time) in new.items(): put(view, path, data, time)
    code, said = mount()
    assert code == 0 and is_mounted(), said
    assert everything(view) == {**day, **new}, (marked, everything(view))
    told = said_in_report()
    assert told['complete'] and told['copied'] == 5 and told['diverged'] == 0, told
"#,
    );
}

#[test]
fn conversations_somebody_copied_into_the_view_already_are_left_as_they_are() {
    replay(
        r#"
older_marker(1000)
for number in range(1, 7): put(disk, record(number), talk(number, 1, 6), 3000 + number)
before = everything(disk)
# Copied with their times. 3 and 4 went on in the view, 5 was cut back and went on, 6 has another name.
for number in (1, 2): put(view, record(number), talk(number, 1, 6), 3000 + number)
put(view, record(3), talk(3, 1, 8), 5003)
put(view, record(4), talk(4, 1, 6) + b'{"type":"custom-title","customTitle":"kept"}\n', 5004)
put(view, record(5), talk(5, 1, 4) + talk(5, 7, 9, after='5-4'), 5005)
put(view, record(6), talk(6, 1, 1).replace(b'line 1', b'named') + talk(6, 2, 7), 5006)
expected = everything(view)

for _ in range(2):
    code, said = mount()
    assert code == 0 and is_mounted(), said
    assert everything(view) == expected, everything(view)
    assert everything(disk) == before, 'the disk keeps its own'
    told = said_in_report()
    assert told['complete'] and told['waiting'] == told['copied'] == 0 and told['diverged'] == 2, told
    assert sorted(told['kept']) == [record(5), record(6)], told
    boot()
"#,
    );
}

#[test]
fn a_running_conversation_never_goes_on_in_the_view_without_its_beginning() {
    replay(
        r#"
older_marker(1000)
put(disk, record(1), talk(1, 1, 400), 3000)
os.makedirs(root + '/proc/77')
with open(root + '/proc/77/cmdline', 'wb') as stream: stream.write(b'claude\0--continue\0')
with open(claude + '/sessions/77.json', 'w') as stream: json.dump({'pid': 77, 'sessionId': session(1)}, stream)
# What it says while the view takes the place of the disk's folder.
for name, line in (('just-before', 401), ('just-after', 402)):
    with open(root + '/' + name, 'wb') as stream:
        stream.write(b'cat >> "$PLACE/' + record(1).encode() + b'" <<\'END\'\n' + talk(1, line, line) + b'END\n')
with open(root + '/just-after', 'a') as stream:
    stream.write('cp "$PLACE/' + record(1) + '" "$ROOT/at-once"\n')

code, said = mount()
assert code == 0 and is_mounted(), said
assert get(root, 'at-once') == talk(1, 1, 400) + talk(1, 402, 402), 'the beginning was there first'
lines = get(view, record(1)).splitlines()
assert set(lines) == set(talk(1, 1, 402).splitlines()) and len(lines) == 403, len(lines)
assert lines[:400] == talk(1, 1, 400).splitlines(), 'in their order'
assert lines[-1] + b'\n' == talk(1, 402, 402), 'and the last one last'
assert get(disk, record(1)) == talk(1, 1, 401), 'it went on in the view'
"#,
    );
}

#[test]
fn the_view_waits_for_a_conversation_in_use_that_cannot_be_copied_yet() {
    replay(
        r#"
if os.geteuid() == 0: sys.exit(0)
older_marker(1000)
put(disk, record(1), talk(1, 1, 3), 3000)
os.makedirs(root + '/proc/77')
with open(root + '/proc/77/cmdline', 'wb') as stream: stream.write(b'claude\0--resume\0' + session(1).encode())
os.chmod(view, 0o500)
code, said = mount()
assert code != 0 and not is_mounted(), said
assert 'in use' in said and session(1) not in said, said
os.chmod(view, 0o700)
code, said = mount()
assert code == 0 and is_mounted(), said
assert get(view, record(1)) == talk(1, 1, 3)
"#,
    );
}

#[test]
fn a_conversation_that_went_on_while_the_view_was_off_is_whole_again() {
    replay(
        r#"
put(view, record(1), talk(1, 1, 4), 1000)
older_marker(2000)
# Switched off while it ran: the disk's folder got the second half alone.
put(disk, record(1), talk(1, 5, 7), 3000)
code, said = mount()
assert code == 0 and is_mounted(), said
assert get(view, record(1)) == talk(1, 1, 7) and when(view, record(1)) == 3000
assert said_in_report()['diverged'] == 0, said_in_report()
"#,
    );
}
