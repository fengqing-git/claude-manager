use std::process::Command;

/// Runs the helper on a scratch disk history and view, then `checks` with the result.
fn migrate(setup: &str, checks: &str) {
    let directory = tempfile::tempdir().expect("a scratch folder");
    let helper = include_str!("../assets/cm-conversations-migrate")
        .split("if __name__ == '__main__':")
        .next()
        .expect("the helper contains source code");
    let script = format!(
        r#"{helper}
import io, contextlib
root = os.path.realpath(sys.argv[1])
disk, view, marker = root + '/disk', root + '/view', root + '/migrated'
report = root + '/report.json'
ID = '00000000-0000-4000-8000-000000000000'
os.makedirs(disk); os.makedirs(view)
def put(base, path, data):
    os.makedirs(os.path.dirname(base + '/' + path), exist_ok=True)
    with open(base + '/' + path, 'wb') as stream: stream.write(data)
def get(base, path):
    with open(base + '/' + path, 'rb') as stream: return stream.read()
def run():
    sys.argv = ['cm-conversations-migrate', disk, view, marker, report]
    out = io.StringIO()
    with contextlib.redirect_stdout(out): code = main()
    return code, json.loads(out.getvalue())
{setup}
{checks}
"#
    );
    let output = cm_platform::std_child_output(
        Command::new("python3")
            .arg("-c")
            .arg(script)
            .arg(directory.path()),
    )
    .expect("Python runs the helper checks");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn the_disk_history_is_copied_once_without_overwriting_anything() {
    migrate(
        r#"
put(disk, '-p/a.jsonl', b'one\ntwo\n')
put(disk, '-p/a/subagents/agent-1.jsonl', b'sub\n')
put(disk, '-p/empty.jsonl', b'')
put(disk, '-p/view-longer.jsonl', b'x\n')
put(view, '-p/view-longer.jsonl', b'x\ny\n')
put(disk, '-p/half.jsonl', b'1\n2\n3\n')
put(view, '-p/half.jsonl', b'1\n')
put(disk, '-p/other.jsonl', b'mine, and longer\n')
put(view, '-p/other.jsonl', b'theirs\n')
os.utime(disk + '/-p/a.jsonl', (1000, 2000))
"#,
        r#"
code, counts = run()
assert code == 0, counts
assert get(view, '-p/a.jsonl') == b'one\ntwo\n'
assert os.stat(view + '/-p/a.jsonl').st_mtime == 2000
assert get(view, '-p/a/subagents/agent-1.jsonl') == b'sub\n'
assert not os.path.exists(view + '/-p/empty.jsonl'), 'placeholders are not copied'
assert get(view, '-p/view-longer.jsonl') == b'x\ny\n'
assert get(view, '-p/half.jsonl') == b'1\n2\n3\n', 'an interrupted copy is completed'
assert get(view, '-p/other.jsonl') == b'theirs\n', 'a different history is kept'
assert counts['diverged'] == 1 and counts['copied'] == 3, counts
assert os.path.exists(marker)
code, again = run()
assert code == 0 and again['copied'] == 0, again
"#,
    );
}

#[test]
fn links_are_not_followed() {
    migrate(
        r#"
put(root, 'secret', b'private\n')
os.makedirs(disk + '/-p')
os.symlink(root + '/secret', disk + '/-p/link.jsonl')
os.symlink(root, disk + '/-q')
"#,
        r#"
code, counts = run()
assert code == 0, counts
assert not os.path.exists(view + '/-p/link.jsonl')
assert not os.path.exists(view + '/-q')
"#,
    );
}

#[test]
fn a_view_that_is_the_disk_history_itself_is_refused() {
    // What a side mount reached by the view looks like: both names lead to one folder.
    migrate(
        r#"
put(disk, '-p/a.jsonl', b'one\n')
"#,
        r#"
sys.argv = ['cm-conversations-migrate', disk, disk + '/../disk', marker]
out = io.StringIO()
with contextlib.redirect_stdout(out): code = main()
assert code == 1, out.getvalue()
assert 'same folder' in out.getvalue()
assert not os.path.exists(marker), 'nothing was copied, so it must run again'
code, counts = run()
assert code == 0 and counts['copied'] == 1, counts
"#,
    );
}

#[test]
fn what_could_not_be_moved_is_reported_and_tried_again() {
    migrate(
        r#"
put(disk, '-p/a.jsonl', b'one\n')
put(disk, '-p/locked.jsonl', b'two\n')
os.chmod(disk + '/-p/locked.jsonl', 0)
"#,
        r#"
if os.geteuid() == 0:
    sys.exit(0)
code, counts = run()
assert code == 1 and counts['failed'] == 1 and not counts['complete'], counts
assert counts['left'] == ['-p/locked.jsonl'] and counts['waiting'] == 0, counts
with open(report) as stream: assert json.load(stream) == counts
os.unlink(view + '/-p/a.jsonl')
os.chmod(disk + '/-p/locked.jsonl', 0o600)
code, counts = run()
assert code == 0 and counts['failed'] == 0 and counts['complete'], counts
assert get(view, '-p/locked.jsonl') == b'two\n'
assert not os.path.exists(view + '/-p/a.jsonl'), 'that one was moved, then deleted'
os.rename(view, root + '/gone')
code, counts = run()
assert code == 1 and 'error' in counts and not counts['complete'], counts
with open(report) as stream: assert 'error' in json.load(stream)
assert root not in json.dumps(counts), 'errors name no folder'
"#,
    );
}

#[test]
fn a_view_that_refuses_a_conversation_leaves_it_waiting() {
    migrate(
        r#"
put(disk, '-p/' + ID + '.jsonl', b'one\n')
put(disk, '-p/' + ID + '/tool-results/1.txt', b'text')
os.makedirs(view + '/-p')
os.chmod(view + '/-p', 0o500)
"#,
        r#"
if os.geteuid() == 0:
    sys.exit(0)
code, counts = run()
assert code == 1 and counts['failed'] == 2 and counts['waiting'] == 1, counts
os.chmod(view + '/-p', 0o700)
code, counts = run()
assert code == 0 and counts['copied'] == 2 and counts['waiting'] == 0, counts
"#,
    );
}

#[test]
fn an_older_marker_is_only_believed_about_the_files_it_counted() {
    migrate(
        r#"
def older(when, **counts):
    with open(marker, 'w') as stream:
        json.dump(dict(dict(seen=0, copied=0, present=0, skipped=0, diverged=0), **counts), stream)
    os.utime(marker, (when, when))
def dated(path, data, when):
    put(disk, path, data)
    os.utime(disk + '/' + path, (when, when))
"#,
        r#"
# Two moved and one since; one of the two was deleted from the view.
dated('-p/a.jsonl', b'a\n', 1000); dated('-p/b.jsonl', b'b\n', 1000); dated('-p/new.jsonl', b'n\n', 3000)
put(view, '-p/a.jsonl', b'a\n')
older(2000, seen=3, copied=2)
code, counts = run()
assert code == 0 and sorted(os.listdir(view + '/-p')) == ['a.jsonl', 'new.jsonl'], counts
assert counts['gone'] == 1 and counts['copied'] == 1, counts

# The marker of another computer, with a clock that was ahead: its files are not these.
os.unlink(view + '/-p/new.jsonl')
older(9000, seen=50, copied=40, present=2)
code, counts = run()
assert code == 0 and sorted(os.listdir(view + '/-p')) == ['a.jsonl', 'b.jsonl', 'new.jsonl'], counts

# A copy that lacks something is completed, however old both are.
put(disk, '-p/a.jsonl', b'a\nb\nc\n'); os.utime(disk + '/-p/a.jsonl', (1000, 1000))
older(9000, seen=3, copied=3)
code, counts = run()
assert code == 0 and get(view, '-p/a.jsonl') == b'a\nb\nc\n', counts
"#,
    );
}

#[test]
fn a_complete_copy_gets_the_time_of_the_conversation() {
    migrate(
        r#"
put(disk, '-p/a.jsonl', b'one\ntwo\n'); os.utime(disk + '/-p/a.jsonl', (1000, 1000))
put(view, '-p/a.jsonl', b'one\ntwo\n'); os.utime(view + '/-p/a.jsonl', (5000, 5000))
# Of one size and time, and still not the same.
put(disk, '-p/b.jsonl', b'one\ntwo\n'); os.utime(disk + '/-p/b.jsonl', (1000, 1000))
put(view, '-p/b.jsonl', b'one\nTWO\n'); os.utime(view + '/-p/b.jsonl', (1000, 1000))
# A copy that was stopped halfway.
put(disk, '-p/c.jsonl', b'one\ntwo\n'); os.utime(disk + '/-p/c.jsonl', (1000, 1000))
put(view, '-p/c.jsonl', b'one\nt'); os.utime(view + '/-p/c.jsonl', (5000, 5000))
"#,
        r#"
code, counts = run()
assert code == 0 and counts['present'] == 1 and counts['diverged'] == 1, counts
assert get(view, '-p/c.jsonl') == b'one\ntwo\n' and counts['copied'] == 1, counts
for name in 'ac': assert os.stat(view + f'/-p/{name}.jsonl').st_mtime == 1000, name
assert get(view, '-p/b.jsonl') == b'one\nTWO\n' and counts['kept'] == ['-p/b.jsonl'], counts
"#,
    );
}

/// Lines as Claude Code writes them, and a check of what the view has of `name` in the end.
const LINES: &str = r#"
def line(number, parent, **more):
    said = dict(type='user', uuid=str(number), parentUuid=parent and str(parent), **more)
    return json.dumps(said, separators=(',', ':')).encode() + b'\n'
def title(name): return json.dumps({'type': 'custom-title', 'customTitle': name}).encode() + b'\n'
def compact(number, after): return line(number, None, subtype='compact_boundary', logicalParentUuid=str(after))
def check(on_disk, in_view, expected, outcome='joined'):
    if os.path.exists(marker): os.unlink(marker)
    put(disk, '-p/a.jsonl', on_disk); put(view, '-p/a.jsonl', in_view)
    code, counts = run()
    assert code == 0 and counts[outcome] == 1, counts
    assert get(view, '-p/a.jsonl') == expected, get(view, '-p/a.jsonl')
    assert get(disk, '-p/a.jsonl') == on_disk
"#;

#[test]
fn a_record_cut_in_two_ends_with_what_was_said_last() {
    migrate(
        LINES,
        r#"
start = line(1, None) + title('old') + line(2, 1)
# The disk's is the later half, whether or not it has the beginning.
check(line(3, 2) + line(4, 3), start, start + line(3, 2) + line(4, 3))
check(start + line(3, 2), start + title('new'), start + title('new') + line(3, 2))
opened = line(9, 2).replace(b'"user"', b'"system"')
check(start + line(3, 2), start + opened, start + opened + line(3, 2))
# The view's is: the last line counts as the end of the conversation.
later = line(3, 2) + title('new') + line(4, 3)
check(start, later, later + start + later)
check(start + line(3, 2), start + line(4, 3), start + line(4, 3) + line(3, 2) + line(4, 3))
# Also when the first line it lacks comes twice.
twice = title('new') + line(3, 2) + title('new')
check(start + twice, start + line(4, 3), start + line(4, 3) + twice + line(4, 3))
# What precedes a compaction is not read again.
check(start + compact(5, 2), line(6, 5) + line(7, 6), line(6, 5) + line(7, 6) + start + compact(5, 2) + line(6, 5) + line(7, 6))
later = line(3, 2) + title('new') + compact(5, 3) + line(6, 5)
check(start, later, later + start + title('new') + compact(5, 3) + line(6, 5))
# Half a line, from a computer that lost power, is no difference and spoils no other line.
check(line(3, 2) + b'{"type":"us', start + b'{"ty', start + b'{"ty\n' + line(3, 2))
"#,
    );
}

/// Claude Code ends every turn with lines that have no id and always say the same.
#[test]
fn a_record_is_joined_where_it_was_cut_whatever_ends_every_turn() {
    migrate(
        LINES,
        r#"
state = b''.join(json.dumps({'type': kind, 'sessionId': ID}).encode() + b'\n' for kind in ('mode', 'permission-mode'))
def said(*numbers): return b''.join(line(number, number - 1 or None) for number in numbers)
def turn(number): return said(number, number + 1) + state
path, first, later = '-p/' + ID + '.jsonl', state + turn(1), turn(3) + turn(5)
halves = [(first, later, later + said(1, 2) + later), (later, first, first + said(3, 4, 5, 6))]
for on_disk, in_view, expected in halves:
    check(on_disk, in_view, expected)
    # Also while Claude Code has it open, when the view's is what was said last.
    if on_disk == first:
        os.unlink(marker); put(disk, path, on_disk); put(view, path, in_view)
        sys.argv = ['cm-conversations-migrate', disk, view, marker, report, ID]
        with contextlib.redirect_stdout(io.StringIO()): code = main()
        assert code == 0 and get(view, path) == expected, get(view, path)
        os.unlink(disk + '/' + path); os.unlink(view + '/' + path)
other = first + line(13, 2) + line(14, 13) + state
check(first + turn(3), other, other, 'diverged')
"#,
    );
}

/// Version 0.1.67 took some records cut in two for two versions, and would not look again.
#[test]
fn what_older_rules_took_for_two_versions_is_looked_at_once_more() {
    migrate(
        LINES,
        r#"
state = json.dumps({'type': 'mode', 'mode': 'normal'}).encode() + b'\n'
first, later = line(1, None) + line(2, 1) + state, line(3, 2) + line(4, 3) + state
one, other = first + line(8, 2), first + line(9, 2)
put(disk, '-p/a.jsonl', first); put(view, '-p/a.jsonl', later)
put(disk, '-p/b.jsonl', one); put(view, '-p/b.jsonl', other)
put(disk, '-p/c.jsonl', first); put(view, '-p/c.jsonl', first)
put(disk, '-p/d.jsonl', first); put(view, '-p/d.jsonl', later)
put(disk, '-p/memory/MEMORY.md', b'old\n'); put(view, '-p/memory/MEMORY.md', b'other\n')
rules, join = join, lambda *_: False
code, counts = run()
assert code == 0 and counts['diverged'] == 4 and counts['present'] == 1, counts
found, seen = json.loads(open(marker).read()), os.stat(marker)
del found['rules']
write_private(marker, json.dumps(found).encode()); os.utime(marker, ns=(seen.st_atime_ns, seen.st_mtime_ns))
# Deleted since, which it stays; so does a memory that was emptied.
os.unlink(view + '/-p/d.jsonl')
put(view, '-p/memory/MEMORY.md', b'')

asked, different = [], ['-p/b.jsonl', '-p/memory/MEMORY.md']
def join(*arguments): asked.append(arguments); return rules(*arguments)
code, counts = run()
assert code == 0 and len(asked) == 2 and counts['kept'] == different, counts
assert counts['joined'] == 1 and counts['diverged'] == 2 and counts['present'] == 0, counts
assert get(view, '-p/a.jsonl') == later + line(1, None) + line(2, 1) + later, get(view, '-p/a.jsonl')
assert get(view, '-p/b.jsonl') == other and get(disk, '-p/b.jsonl') == one
assert not os.path.exists(view + '/-p/d.jsonl') and get(view, '-p/memory/MEMORY.md') == b''
code, counts = run()
assert code == 0 and len(asked) == 2 and counts['kept'] == different, counts
"#,
    );
}

#[test]
fn two_versions_of_a_conversation_stay_two() {
    migrate(
        LINES,
        r#"
start = line(1, None) + line(2, 1)
def stays(on_disk, in_view): check(on_disk, in_view, in_view, 'diverged')
stays(start + line(8, 2), start + line(9, 2))
# Named in its first line and cut back to the second since.
named = line(1, None, name='x') + line(2, 1)
stays(start + line(3, 2), named)
stays(start + line(3, 2) + line(4, 3), named + line(9, 2) + line(10, 9))
stays(start + title('old'), start + line(3, 2))
stays(b'mine, and longer\n', b'theirs\n')
"#,
    );
}

#[test]
fn a_line_written_while_a_record_is_completed_stays_the_last() {
    migrate(
        LINES,
        r#"
path, start = '-p/' + ID + '.jsonl', line(1, None) + line(2, 1)
add = Rest.add
def interrupted(self, *arguments):
    if written:
        with open(view + '/' + path, 'ab') as stream: stream.write(written.pop(0))
    return add(self, *arguments)
Rest.add = interrupted
for there in (start, start + title('new')):
    written = [line(4, 3), line(5, 4), line(6, 5)]
    put(disk, path, start + line(3, 2)); put(view, path, there)
    sys.argv = ['cm-conversations-migrate', disk, view, marker, report, ID]
    with contextlib.redirect_stdout(io.StringIO()): code = main()
    lines = get(view, path)
    assert code == 0 and not written, written
    assert set(lines.splitlines()) == set((there + b''.join(line(n, n - 1) for n in range(3, 7))).splitlines())
    assert lines.startswith(there) and lines.endswith(line(6, 5)), lines

# And one whose file it makes at the moment the copy would.
os.unlink(view + '/' + path); os.unlink(marker)
written, opened = [line(4, 3)], os.open
def faster(name, flags, *arguments, **more):
    if flags & os.O_EXCL and written: put(view, path, written.pop(0))
    return opened(name, flags, *arguments, **more)
os.open = faster
with contextlib.redirect_stdout(io.StringIO()): code = main()
os.open = opened
assert code == 0 and get(view, path) == line(4, 3) + start + line(3, 2) + line(4, 3), get(view, path)
"#,
    );
}

#[test]
fn a_process_number_used_again_is_no_running_conversation() {
    migrate(
        r#"
PROC = root + '/proc'
def process(pid, command, started):
    put(PROC, str(pid) + '/cmdline', command)
    put(PROC, str(pid) + '/stat', b'%d (a (b) c) S ' % pid + b'0 ' * 18 + b'%d 0 0\n' % started)
def registered(pid, session, **more):
    put(root, 'sessions/%d.json' % pid, json.dumps(dict(pid=pid, sessionId=session, **more)).encode())
"#,
        r#"
other = ID.replace('0', '1')
process(10, b'claude\0', 500); registered(10, ID, procStart='500')
process(11, b'claude\0', 900); registered(11, other, procStart='400')
process(12, b'vim\0', 100); registered(12, other)
registered(13, other)
running = Running(root)
assert running.ids == {ID} and running.is_any and running.is_unsure, vars(running)
put(PROC, '11/cmdline', b'/opt/claude/versions/2/claude\0--resume\0' + other.encode())
assert Running(root).ids == {ID, other}
for pid in (10, 11): os.rename(PROC + '/%d' % pid, root + '/ended-%d' % pid)
running = Running(root)
assert not running.ids and not running.is_any and not running.is_unsure, vars(running)
"#,
    );
}

#[test]
fn a_share_that_hangs_holds_up_the_mount_for_a_moment_only() {
    migrate(
        r#"
PROC = root + '/proc'
put(disk, '-p/a.jsonl', b'one\n')
def first_pass():
    sys.argv = ['cm-conversations-migrate', '--before', disk, view, marker]
    with contextlib.redirect_stdout(io.StringIO()): return main()
"#,
        r#"
os.makedirs(PROC)
assert first_pass() == 0 and signal.alarm(0) == ALONE_LIMIT_S

child = os.fork()
if not child:
    ALONE_LIMIT_S, settle = 1, lambda *_, **more: time.sleep(20)
    os._exit(first_pass())
status = os.waitpid(child, 0)[1]
assert os.WIFSIGNALED(status) and os.WTERMSIG(status) == signal.SIGALRM, status

# Somebody uses a conversation: the view waits for it.
put(PROC, '10/cmdline', b'claude\0--resume\0' + ID.encode())
assert first_pass() == 0 and signal.alarm(0) == 0
"#,
    );
}
