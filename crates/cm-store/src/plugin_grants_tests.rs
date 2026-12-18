use pretty_assertions::assert_eq;

use super::*;

const PLUGIN: &str = "0193e4f2-7c1e-7b0e-9a56-2d4c1f7b9e10";

fn id(number: u32) -> String {
    format!("00000000-0000-4000-8000-{number:012}")
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + seconds).unwrap()
}

fn asked(number: u32, seconds: i64) -> PluginGrantRow {
    PluginGrantRow {
        id: id(number),
        plugin_id: PLUGIN.to_owned(),
        slug: "sample-plugin".to_owned(),
        name: "範例插件".to_owned(),
        peer_label: "小陳".to_owned(),
        requested_at: at(seconds),
        allowed_at: None,
        started_at: None,
        ended: None,
        connections: 0,
        refused: Vec::new(),
    }
}

#[test]
fn a_session_stays_one_record_as_it_goes_on() {
    let mut store = Store::open_in_memory().unwrap();
    let mut row = asked(1, 0);
    store.save_plugin_grant(&row, at(0)).unwrap();
    assert_eq!(store.plugin_grants(10).unwrap(), [row.clone()]);

    row.allowed_at = Some(at(20));
    row.started_at = Some(at(30));
    row.connections = 3;
    row.refused = vec![("system.reset".to_owned(), 1)];
    store.save_plugin_grant(&row, at(40)).unwrap();
    row.ended = Some((at(90), "byPerson".to_owned()));
    row.connections = 7;
    row.refused = vec![("plugin.*".to_owned(), 4), ("system.reset".to_owned(), 2)];
    store.save_plugin_grant(&row, at(90)).unwrap();
    assert_eq!(store.plugin_grants(10).unwrap(), [row]);
}

#[test]
fn the_newest_come_first_even_when_the_clock_went_back() {
    let mut store = Store::open_in_memory().unwrap();
    for (number, seconds) in [(1, 100), (2, 50), (3, 70)] {
        store
            .save_plugin_grant(&asked(number, seconds), at(100))
            .unwrap();
    }
    let ids = |limit| -> Vec<String> {
        let rows = store.plugin_grants(limit).unwrap();
        rows.into_iter().map(|row| row.id).collect()
    };
    assert_eq!(ids(10), [id(3), id(2), id(1)]);
    assert_eq!(ids(2), [id(3), id(2)]);
    assert!(ids(0).is_empty());
}

#[test]
fn what_the_last_run_left_open_ends_once() {
    let mut store = Store::open_in_memory().unwrap();
    let mut over = asked(1, 0);
    over.ended = Some((at(5), "refused".to_owned()));
    store.save_plugin_grant(&over, at(5)).unwrap();
    store.save_plugin_grant(&asked(2, 10), at(10)).unwrap();

    assert_eq!(
        store.finish_plugin_grants("daemonStopped", at(60)).unwrap(),
        1
    );
    assert_eq!(
        store.finish_plugin_grants("daemonStopped", at(70)).unwrap(),
        0
    );
    let ends: Vec<_> = store
        .plugin_grants(10)
        .unwrap()
        .into_iter()
        .map(|row| row.ended)
        .collect();
    assert_eq!(
        ends,
        [
            Some((at(60), "daemonStopped".to_owned())),
            Some((at(5), "refused".to_owned()))
        ]
    );
}

#[test]
fn old_records_go_with_what_they_were_refused() {
    let mut store = Store::open_in_memory().unwrap();
    let mut old = asked(1, 0);
    old.refused = vec![("backup.*".to_owned(), 1)];
    store.save_plugin_grant(&old, at(0)).unwrap();
    let later = at(PLUGIN_GRANT_DAYS * 24 * 60 * 60 + 1);
    let mut new = asked(2, 0);
    new.requested_at = later;
    store.save_plugin_grant(&new, later).unwrap();

    assert_eq!(store.plugin_grants(10).unwrap(), [new]);
    let left: i64 = store
        .conn
        .query_row("SELECT count(*) FROM plugin_grant_refusals", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(left, 0);
}

#[test]
fn only_the_newest_thousand_are_kept() {
    let mut store = Store::open_in_memory().unwrap();
    let kept = u32::try_from(MAX_PLUGIN_GRANTS).unwrap();
    for number in 0..kept + 3 {
        store
            .save_plugin_grant(&asked(number, i64::from(number)), at(i64::from(number)))
            .unwrap();
    }
    let rows = store.plugin_grants(usize::MAX).unwrap();
    assert_eq!(rows.len(), MAX_PLUGIN_GRANTS);
    assert_eq!(rows.first().unwrap().id, id(kept + 2));
    assert_eq!(rows.last().unwrap().id, id(3));
}
