//! Runs the temporary files helper's own tests against a made-up `/tmp`, home folder and `/proc`.
#![cfg(unix)]

use std::path::Path;
use std::process::Command;

#[test]
fn scratch_helper_contract() {
    let python = cm_platform::std_child_output(Command::new("python3").args([
        "-I",
        "-c",
        "import sys; print(sys.version_info >= (3, 9))",
    ]));
    if !python.is_ok_and(|result| result.stdout.starts_with(b"True")) {
        eprintln!("skipped: no Python 3.9 or later");
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let output = cm_platform::std_child_output(
        Command::new("python3")
            .args(["-I", "-B"])
            .arg(root.join("tests/python/scratch_test.py"))
            .arg(root.join("src/scratch")),
    )
    .expect("temporary files helper test subprocess");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
