use cm_instance::testing::{disk_location, write_location_marker};
use cm_proto::{CheckOutcome as O, CheckStatus as S};
use jiff::Timestamp;
use pretty_assertions::assert_eq;

use super::*;

const GIB: u64 = 1024 * 1024 * 1024;
const PLACE: &str = "/Volumes/T7/Claude Manager Linux";

fn on_disk(available_bytes: u64, is_encrypted: Option<bool>) -> io::Result<DiskFacts> {
    Ok(DiskFacts {
        mount_point: "/Volumes/T7".into(),
        file_system: "APFS".into(),
        available_bytes,
        is_external: true,
        is_encrypted,
    })
}

/// What each of `lines` says, all of them about `PLACE`.
fn told(lines: &[Check]) -> Vec<(CheckId, CheckStatus, CheckOutcome)> {
    lines
        .iter()
        .map(|line| {
            assert!(line.id.outcomes().contains(&line.outcome), "{}", line.key());
            assert_eq!(line.params["path"], PLACE);
            (line.id, line.status, line.outcome)
        })
        .collect()
}

#[test]
fn a_place_has_the_room_its_disk_has() {
    for (available, status, outcome, free) in [
        (30 * GIB, S::Ok, O::Ok, "30"),
        (30 * GIB - 1, S::Warning, O::Low, "29"),
        (10 * GIB - 1, S::Error, O::Critical, "9"),
    ] {
        let found = lines(PLACE, &on_disk(available, Some(true)));
        assert_eq!(told(&found)[0], (CheckId::DiskLocation, status, outcome));
        assert_eq!(found[0].params["free"], free);
    }
}

#[test]
fn a_mac_also_says_whether_the_disk_of_a_place_is_encrypted() {
    for (is_encrypted, status, outcome) in [
        (Some(true), S::Ok, O::Ok),
        (Some(false), S::Warning, O::Off),
        (None, S::Info, O::Unknown),
    ] {
        let found = told(&lines(PLACE, &on_disk(100 * GIB, is_encrypted)));
        let encryption = (CheckId::DiskLocationEncryption, status, outcome);
        assert_eq!(
            found.get(1).copied(),
            cfg!(target_os = "macos").then_some(encryption)
        );
        assert!(found.len() <= 2, "{found:?}");
    }
}

#[test]
fn a_place_out_of_reach_only_says_why() {
    use io::ErrorKind as Kind;
    for (kind, status, outcome) in [
        (Kind::NotFound, S::Error, O::Missing),
        (Kind::TimedOut, S::Error, O::Missing),
        (Kind::NotADirectory, S::Error, O::Missing),
        (Kind::InvalidData, S::Error, O::Missing),
        (Kind::PermissionDenied, S::Error, O::Denied),
        (Kind::Unsupported, S::Warning, O::Unknown),
    ] {
        let found = told(&lines(PLACE, &Err(kind.into())));
        assert_eq!(found, [(CheckId::DiskLocation, status, outcome)], "{kind}");
    }
}

#[test]
fn trouble_with_a_place_nothing_uses_is_no_problem() {
    let away = lines(PLACE, &Err(io::ErrorKind::NotFound.into())).remove(0);
    assert_eq!(weighed(away.clone(), true).status, S::Error);
    assert_eq!(weighed(away, false).status, S::Info);
    let fine = lines(PLACE, &on_disk(100 * GIB, Some(true))).remove(0);
    assert_eq!(weighed(fine, false).status, S::Ok);
}

#[test]
fn only_the_place_the_user_chose_counts() {
    let scratch = tempfile::tempdir().unwrap();
    let place = disk_location(scratch.path());
    assert!(facts(&place).unwrap().available_bytes > 0);

    let another = r#"{"format":1,"id":"00000000-0000-4000-8000-000000000001","profile":"dev"}"#;
    write_location_marker(&place.root, another);
    let refused = facts(&place).unwrap_err();
    assert_eq!(refused.kind(), io::ErrorKind::InvalidData);
    std::fs::remove_dir_all(&place.root).unwrap();
    let away = facts(&place).unwrap_err();
    assert_eq!(away.kind(), io::ErrorKind::NotFound);
}

fn leftover(location: DiskLocationId, path: &str, account: &str) -> DiskLeftoverRecord {
    let instance = InstanceId::generate();
    DiskLeftoverRecord {
        location,
        folder: instance.to_string(),
        instance,
        move_id: None,
        path: path.into(),
        account: account.into(),
        deleted_at: Timestamp::UNIX_EPOCH,
    }
}

#[test]
fn what_deleted_accounts_left_is_one_line_for_each_place() {
    const FORGOTTEN: &str = "/Volumes/Old/Claude Manager Linux";
    let known = DiskLocationRecord {
        id: DiskLocationId::generate(),
        path: PLACE.into(),
        created_at: Timestamp::UNIX_EPOCH,
    };
    let forgotten = DiskLocationId::generate();
    let still_there = leftover(known.id, PLACE, "Still there");
    let accounts = HashSet::from([still_there.instance]);
    let records = [
        leftover(known.id, "/Volumes/T7 1/Claude Manager Linux", "Work"),
        leftover(known.id, PLACE, "Home"),
        leftover(known.id, PLACE, "Work"),
        still_there,
        leftover(forgotten, FORGOTTEN, "Old"),
    ];

    let lines = left_behind(&records, &accounts, &[known]);

    let told: BTreeMap<&str, &str> = lines
        .iter()
        .map(|line| {
            assert_eq!(
                (line.id, line.status, line.outcome),
                (CheckId::DiskLocation, S::Info, O::Leftover)
            );
            (
                line.params["path"].as_str(),
                line.params["accounts"].as_str(),
            )
        })
        .collect();
    assert_eq!(
        told,
        BTreeMap::from([(FORGOTTEN, "Old"), (PLACE, "Work\nHome")])
    );
    assert_eq!(lines.len(), 2);
    assert!(left_behind(&records[3..4], &accounts, &[]).is_empty());
}
