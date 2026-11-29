//! The app reads the dispatch default tables (profile classes, preset role kinds) from
//! `fixtures/dispatch_defaults.json`; `CM_WRITE_CHOICE_FIXTURES=1` writes it from cm-proto.

#![allow(clippy::unwrap_used)]

#[test]
fn the_default_tables_are_the_fixture() {
    let made = format!(
        "{}\n",
        serde_json::to_string_pretty(&cm_proto::dispatch_defaults()).unwrap()
    );
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/dispatch_defaults.json"
    );
    if std::env::var_os("CM_WRITE_CHOICE_FIXTURES").is_some_and(|value| value == "1") {
        std::fs::write(path, &made).unwrap();
    }
    assert_eq!(std::fs::read_to_string(path).unwrap(), made);
}
