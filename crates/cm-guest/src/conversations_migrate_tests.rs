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
with open(report) as stream: assert json.load(stream) == counts
assert not os.path.exists(marker), 'it runs again next time'
os.chmod(disk + '/-p/locked.jsonl', 0o600)
code, counts = run()
assert code == 0 and counts['failed'] == 0 and counts['complete'], counts
with open(report) as stream: assert json.load(stream)['complete']
assert os.path.exists(marker)
os.rename(view, root + '/gone')
code, counts = run()
assert code == 1 and 'error' in counts and not counts['complete'], counts
with open(report) as stream: assert 'error' in json.load(stream)
"#,
    );
}
