//! Runs the CLAUDE.md helper's own tests against a temporary home folder.
#![cfg(unix)]

use std::path::Path;
use std::process::Command;

#[test]
fn claude_instructions_helper_contract() {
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
            .arg("-I")
            .arg(root.join("tests/python/claude_instructions_test.py"))
            .arg(root.join("src/claude_instructions")),
    )
    .expect("CLAUDE.md helper test subprocess");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
