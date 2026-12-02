//! What judging a large folder costs. Run on its own, optimized, for the numbers:
//! `cargo test --release -p cm-virtiofs speed -- --ignored --nocapture --test-threads 1`

use std::time::{Duration, Instant};

use cm_conversations::RECHECK;

use super::super::view::View;
use super::*;

const RECORDS: usize = 2_000;

fn timed<T>(what: &str, rounds: u32, mut run: impl FnMut() -> T) -> Duration {
    let start = Instant::now();
    for _ in 0..rounds {
        run();
    }
    let each = start.elapsed() / rounds;
    println!("{what}: {each:?}");
    each
}

#[test]
#[ignore = "a measurement"]
fn cost_of_a_folder_with_many_records() {
    let fixture = Fixture::new(&["/x/app"]);
    let project = fixture.library("-x-app");
    fs::create_dir(&project).expect("mkdir");
    // About what Claude Code writes before it first names the folder.
    let first = format!(
        "{{\"type\":\"mode\",\"text\":\"{}\"}}\n",
        "m".repeat(3 << 10)
    );
    let record = |index: usize| {
        let cwd = format!("/x/app/{}", index % 20);
        let rest = "x".repeat(60 << 10);
        let line = format!("{{\"type\":\"user\",\"cwd\":\"{cwd}\"}}\n{{\"rest\":\"{rest}\"}}\n");
        let name = format!("{index:08x}-4f50-4a6b-8c7d-9e0f1a2b3c4d.jsonl");
        fs::write(project.join(name), format!("{first}{line}")).expect("write");
    };
    (0..RECORDS).for_each(record);

    let share = view_share(&fixture.base, "library", &["/x/app"]);
    let view = View::new(share.conversations.as_ref().expect("a view"));
    let library = fs::File::open(fixture.base.join("library")).expect("library");
    let start = Instant::now();
    let judge = |at| {
        view.verdict_at(&library, "-x-app", 0, at)
            .expect("a verdict")
    };
    timed("cold: every record read", 1, || judge(start));
    timed("warm: nothing changed", 10_000, || judge(start));
    let mut at = start;
    timed("rechecked: listed, none read", 50, || {
        at += RECHECK;
        judge(at)
    });
    let mut index = RECORDS;
    let making = timed("(making a record)", 50, || {
        record(index);
        index += 1;
    });
    let both = timed("a new record, with making it", 50, || {
        record(index);
        index += 1;
        judge(at)
    });
    println!("a new record: {:?}", both.saturating_sub(making));
    let node = fixture.lookup(fixture.root, "-x-app").expect("lookup");
    timed("a request inside the folder", 100_000, || {
        fixture.tree.require_shown(node)
    });
    timed("a lookup at the root", 10_000, || {
        fixture.lookup(fixture.root, "-x-app")
    });
}

/// As many folders and records as this project's own computer has, listed at the root.
#[test]
#[ignore = "a measurement"]
fn cost_of_listing_many_folders() {
    let fixture = Fixture::new(&["/x/app"]);
    for folder in 0..146 {
        let project = fixture.library(&format!("-x-app-{folder}"));
        fs::create_dir(&project).expect("mkdir");
        for index in 0..40 {
            let name = format!("{index:08x}-4f50-4a6b-8c7d-9e0f1a2b3c4d.jsonl");
            write_record(&project.join(name), &format!("/x/app/{folder}"));
        }
    }
    timed("the first listing", 1, || fixture.list(fixture.root));
    timed("the next ones", 200, || fixture.list(fixture.root));
    let code = cm_conversations::project_key(env!("CARGO_MANIFEST_DIR"));
    let shared = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let shared = shared.ancestors().nth(3).expect("above");
    let shared = shared.to_str().expect("a plain path");
    let rules = Rules::new(vec![Folder::new(shared, shared)]);
    let judge = cm_conversations::Judge::new(&rules);
    timed("telling a code by the folders here", 200, || {
        assert!(judge.is_told_by_code(0, &code));
    });
}
