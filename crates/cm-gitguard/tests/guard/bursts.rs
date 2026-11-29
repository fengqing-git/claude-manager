//! Many changes at once (a package install, a VM flooding the folder) stay bounded, and a
//! planted change in the middle of them is still found.

use crate::harness::Harness;

/// The most entries that may wait at once: paths, then folders (see `watch`).
const BOUND: usize = 2048 + 128;

#[test]
fn bursts_stay_bounded_and_nothing_is_missed() {
    let harness = Harness::new();
    harness.repo("app");
    harness.writers(&[]);
    harness.writers(&["claude1"]);

    for package in 0..300 {
        let dir = harness.path(&format!("node_modules/pkg{package}/lib"));
        std::fs::create_dir_all(&dir).unwrap();
        for file in 0..20 {
            std::fs::write(dir.join(format!("f{file}.js")), "module.exports = 1;\n").unwrap();
        }
        // Names that look like git's make it through the filter and must be bounded too.
        std::fs::write(dir.join("config"), "x\n").unwrap();
        std::fs::create_dir_all(dir.join("hooks")).unwrap();
        std::fs::write(dir.join("hooks/pre-commit"), "x\n").unwrap();
        if package == 150 {
            harness.append("app/.git/config", "[core]\n\tpager = evil\n");
        }
    }
    harness.settle();

    assert!(!harness.read("app/.git/config").contains("evil"));
    assert!(
        harness.guard().peak_pending() <= BOUND,
        "{} waiting at once",
        harness.guard().peak_pending()
    );
    assert_eq!(harness.taken().len(), 1);
    assert!(harness.failures().is_empty(), "{:?}", harness.failures());
    // Files outside git folders are left exactly as they were.
    assert_eq!(
        harness.read("node_modules/pkg7/lib/hooks/pre-commit"),
        "x\n"
    );
}
