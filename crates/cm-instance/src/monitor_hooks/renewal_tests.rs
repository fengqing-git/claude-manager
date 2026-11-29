use super::HELPER;
use super::tests::python;

/// The helper with the user's state folder moved into `folder/state`.
const IN_STATE: &str = r#"
import io
state = os.path.join(folder, 'state', 'claude-manager')
module.events_folder = lambda: state
path = os.path.join(state, module.RENEWAL_NAME)

def run(operation, given=b''):
    stdin, stdout = sys.stdin, sys.stdout
    sys.stdin, sys.stdout = io.TextIOWrapper(io.BytesIO(given)), io.StringIO()
    try:
        code = module.main([operation])
        return code, sys.stdout.getvalue().strip()
    finally:
        sys.stdin, sys.stdout = stdin, stdout

def mode(path):
    return oct(os.lstat(path).st_mode & 0o7777)

def read(path):
    with open(path, 'rb') as file:
        return file.read().decode()
"#;

fn helper_in_state(body: &str) -> serde_json::Value {
    let folder = tempfile::tempdir().unwrap();
    let output = python(HELPER, folder.path(), &format!("{IN_STATE}\n{body}"));
    serde_json::from_str(output.trim()).unwrap()
}

#[test]
fn the_reminder_is_written_for_the_user_alone_and_removed_when_it_clears() {
    let output = helper_in_state(
        r#"
reminder = b'{"v":1,"expired":false,"daysLeft":2,"title":"\xe5\x8d\xb3\xe5\xb0\x87\xe5\x88\xb0\xe6\x9c\x9f"}'
written = run('renewal', reminder)
contents = read(path)
modes = [mode(path), mode(state)]
again = run('renewal', b'{"v":1,"expired":true}')
replaced = read(path)
left = sorted(os.listdir(state))
removed = run('renewal', b'')
removed_again = run('renewal', b'')
print(json.dumps([written, contents, modes, again, replaced, left, removed, removed_again,
    os.path.exists(path)]))
"#,
    );
    assert_eq!(
        output,
        serde_json::json!([
            [0, r#"{"state":"written"}"#],
            r#"{"v":1,"expired":false,"daysLeft":2,"title":"即將到期"}"#,
            ["0o600", "0o700"],
            [0, r#"{"state":"written"}"#],
            r#"{"v":1,"expired":true}"#,
            ["renewal.json"],
            [0, r#"{"state":"removed"}"#],
            [0, r#"{"state":"removed"}"#],
            false,
        ])
    );
}

#[test]
fn only_a_json_object_of_bounded_size_is_written() {
    let output = helper_in_state(
        r#"
results = [run('renewal', given) for given in
    (b'[1]', b'"text"', b'not json', b'{"title":"' + b'x' * (64 << 10) + b'"}')]
print(json.dumps([[code for code, _ in results], os.path.exists(path)]))
"#,
    );
    assert_eq!(output, serde_json::json!([[3, 3, 1, 3], false]));
}

#[test]
fn a_link_in_place_of_the_reminder_is_replaced_not_followed() {
    let output = helper_in_state(
        r#"
os.makedirs(state, 0o700)
target = os.path.join(folder, 'elsewhere')
open(target, 'w').write('keep')
os.symlink(target, path)
written = run('renewal', b'{"v":1}')
print(json.dumps([written[0], read(target), os.path.islink(path), read(path)]))
"#,
    );
    assert_eq!(output, serde_json::json!([0, "keep", false, r#"{"v":1}"#]));
}

#[test]
fn clearing_the_monitoring_files_removes_the_reminder_too() {
    let output = helper_in_state(
        r#"
run('renewal', b'{"v":1}')
cleared = run('clear')
print(json.dumps([cleared, os.path.exists(path), os.path.exists(state)]))
"#,
    );
    assert_eq!(
        output,
        serde_json::json!([[0, r#"{"state":"cleared"}"#], false, false])
    );
}
