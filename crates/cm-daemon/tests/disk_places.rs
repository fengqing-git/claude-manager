//! Where accounts' Linux disks may go and are (`diskLocation.*`): which folders are refused and
//! why, where new accounts' disks go, and a place that is found again under another path. The
//! accounts run on cm-instance's fake hypervisor.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::path::{Path, PathBuf};

use cm_client::{Client, EventStream};
use cm_daemon::Endpoints;
use cm_daemon::testing::{MovePoint, stop_moves_at};
use cm_model::{DiskLocationId, InstanceId};
use cm_proto::{
    AddFolder, ApiError, CheckDiskFolder, DiskFolderCheck, DiskLocations, DiskTarget, ErrorCode,
    Event, InstanceState, InstanceStatus, InstanceTarget, InstanceView, MoveDisk, RelocateDisks,
    SetDefaultDiskLocation, StartInstance, StopInstance, method,
};
use cm_store::DiskLocationRecord;
use common::real::{RealDaemon, exit_ip_service};
use common::{WAIT, canonical, create_instance, next_event};
use tempfile::TempDir;

/// The folder name of a development build.
const NAME: &str = "Claude Manager Linux (dev)";

/// Disks that can be mounted under another name.
struct Volumes {
    _computer: TempDir,
    root: PathBuf,
}

impl Volumes {
    fn new() -> Self {
        let computer = TempDir::new().unwrap();
        Self {
            root: canonical(computer.path()),
            _computer: computer,
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    fn mount(&self, name: &str) -> PathBuf {
        let path = self.path(name);
        std::fs::create_dir(&path).unwrap();
        path
    }

    fn rename(&self, from: &str, to: &str) {
        std::fs::rename(self.path(from), self.path(to)).unwrap();
    }
}

fn text(path: &Path) -> String {
    path.to_str().unwrap().to_owned()
}

fn to_folder(path: &Path) -> DiskTarget {
    DiskTarget::Folder { path: text(path) }
}

async fn start_daemon(
    location: Option<DiskLocationRecord>,
) -> (RealDaemon, Client, Vec<InstanceId>) {
    let endpoints = Endpoints {
        exit_ip: exit_ip_service(),
        ..Endpoints::unchecked()
    };
    let (daemon, accounts) = RealDaemon::start_with_disks_in(location, &["Work"], endpoints).await;
    let (client, ids) = daemon.made_ready(accounts).await;
    (daemon, client, ids)
}

/// "Work", whose disk is on `disk`, made by the app itself and stopped again.
async fn with_disk_on(disk: &Path) -> (RealDaemon, Client, InstanceId, DiskLocationId) {
    let made = cm_platform::prepare_disk_location(
        disk,
        &cm_platform::DiskFolderRules {
            profile: cm_model::Profile::Dev,
            own: Vec::new(),
            shared: Vec::new(),
            needed_bytes: None,
        },
    )
    .unwrap();
    let id = made.id.into();
    let location = DiskLocationRecord {
        id,
        path: text(&made.root),
        created_at: jiff::Timestamp::now(),
    };
    let (daemon, client, accounts) = start_daemon(Some(location)).await;
    start(&client).await.unwrap();
    stop(&client).await;
    (daemon, client, accounts[0], id)
}

async fn start(client: &Client) -> Result<InstanceStatus, ApiError> {
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
}

async fn stop(client: &Client) {
    client
        .call::<method::InstanceStop>(StopInstance {
            instance: "Work".into(),
            force: false,
        })
        .await
        .unwrap();
}

/// Waits until "Work" is `as_wanted`.
async fn work_becomes(client: &Client, as_wanted: impl Fn(&InstanceView) -> bool) {
    let started = std::time::Instant::now();
    loop {
        let work = InstanceTarget {
            instance: "Work".into(),
        };
        let shown = client.call::<method::InstanceGet>(work).await.unwrap();
        if as_wanted(&shown) {
            return;
        }
        assert!(started.elapsed() < WAIT, "{:?}", shown.status);
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

async fn list(client: &Client) -> DiskLocations {
    client.call::<method::DiskLocationList>(()).await.unwrap()
}

/// The places as clients are told of them next, once they are `as_wanted`.
async fn told(
    events: &mut EventStream,
    as_wanted: impl Fn(&DiskLocations) -> bool,
) -> DiskLocations {
    let is_wanted =
        |event: &Event| matches!(event, Event::DiskLocationsChanged(places) if as_wanted(places));
    match next_event(events, is_wanted).await {
        Event::DiskLocationsChanged(places) => *places,
        other => panic!("{other:?}"),
    }
}

async fn check(client: &Client, folder: &Path) -> Result<DiskFolderCheck, ApiError> {
    client
        .call::<method::DiskLocationCheck>(CheckDiskFolder { path: text(folder) })
        .await
}

async fn set_default(client: &Client, to: DiskTarget) -> Result<DiskLocations, ApiError> {
    client
        .call::<method::DiskLocationSetDefault>(SetDefaultDiskLocation { to })
        .await
}

async fn relocate(
    client: &Client,
    location: DiskLocationId,
    to: &Path,
) -> Result<DiskLocations, ApiError> {
    client
        .call::<method::DiskLocationRelocate>(RelocateDisks {
            location,
            path: text(to),
        })
        .await
}

fn reason<T: std::fmt::Debug>(refused: Result<T, ApiError>) -> String {
    let error = refused.unwrap_err();
    assert_eq!(error.code, ErrorCode::DiskLocationUnusable, "{error:?}");
    error.param("reason").unwrap().to_owned()
}

#[tokio::test]
async fn new_accounts_disks_go_where_the_person_chose() {
    let volumes = Volumes::new();
    let disk = volumes.mount("Disk");
    let (daemon, client, accounts) = start_daemon(None).await;
    let before = list(&client).await;
    assert_eq!(before.default.path, text(daemon.daemon.paths.data_dir()));
    assert_eq!(before.default.accounts[0].instance, accounts[0]);
    assert!(before.default.available_bytes.is_some());
    assert!(before.locations.is_empty() && before.new_accounts.is_none());

    let seen = check(&client, &disk).await.unwrap();
    assert_eq!(seen.path, text(&disk.join(NAME)));
    assert_eq!(seen.existing, None);
    assert!(!disk.join(NAME).exists(), "looking makes nothing");

    let after = set_default(&client, to_folder(&disk)).await.unwrap();
    let [place] = after.locations.as_slice() else {
        panic!("{after:?}");
    };
    assert_eq!(after.new_accounts, place.id);
    assert_eq!(place.path, text(&disk.join(NAME)));
    assert!(place.missing.is_none() && place.accounts.is_empty());
    assert!(disk.join(NAME).join("location.json").is_file());
    let next = create_instance(&client, "Next", None).await.instance;
    assert_eq!(next.disk_location, place.id);

    // The same folder is the same place, chosen itself or by the folder around it.
    for again in [disk.clone(), disk.join(NAME)] {
        assert_eq!(check(&client, &again).await.unwrap().existing, place.id);
        let same = set_default(&client, to_folder(&again)).await.unwrap();
        assert_eq!(same.locations.len(), 1);
        assert_eq!(same.new_accounts, place.id);
    }

    let back = set_default(&client, DiskTarget::Default).await.unwrap();
    assert_eq!(back.new_accounts, None);
    assert_eq!(back.locations[0].accounts[0].instance, next.id);
    let known = DiskTarget::Location {
        id: place.id.unwrap(),
    };
    let chosen = set_default(&client, known).await.unwrap();
    assert_eq!(chosen.new_accounts, place.id);
    daemon.stop().await;
}

#[tokio::test]
async fn folders_that_accounts_see_or_that_are_our_own_are_refused() {
    let volumes = Volumes::new();
    let disk = volumes.mount("Disk");
    let project = disk.join("project");
    std::fs::create_dir(&project).unwrap();
    let (daemon, client, accounts) = start_daemon(None).await;
    client
        .call::<method::FolderAdd>(AddFolder {
            path: text(&project),
            instances: vec![accounts[0].to_string()],
            replace: false,
        })
        .await
        .unwrap();

    for refused in [
        check(&client, &project).await.map(drop),
        set_default(&client, to_folder(&project)).await.map(drop),
    ] {
        let error = refused.unwrap_err();
        assert_eq!(error.code, ErrorCode::DiskLocationUnusable);
        assert_eq!(error.param("reason"), Some("shared"));
        assert_eq!(error.param("path"), Some(text(&project).as_str()));
        assert_eq!(error.param("account"), Some("claude1"));
    }
    let own = canonical(daemon.daemon.paths.data_dir());
    assert_eq!(reason(check(&client, &own).await), "own_folder");
    let gone = volumes.path("gone");
    assert_eq!(reason(check(&client, &gone).await), "missing");
    assert_eq!(std::fs::read_dir(&project).unwrap().count(), 0);
    assert!(list(&client).await.locations.is_empty());
    daemon.stop().await;
}

#[tokio::test]
async fn a_disk_under_another_name_is_pointed_at_again() {
    let volumes = Volumes::new();
    let disk = volumes.mount("Disk");
    let (daemon, client, account, id) = with_disk_on(&disk).await;
    volumes.rename("Disk", "Disk 1");
    let failed = start(&client).await.unwrap_err();
    assert_eq!(failed.code, ErrorCode::DiskMissing);
    let shown = client
        .call::<method::DiskLocationRecheck>(())
        .await
        .unwrap();
    let missing = shown.locations[0].missing.clone().unwrap();
    assert_eq!(missing.path, text(&disk.join(NAME)));
    assert_eq!(shown.locations[0].available_bytes, None);
    assert_eq!(shown.locations[0].accounts[0].bytes, None);
    let away = set_default(&client, DiskTarget::Location { id }).await;
    assert_eq!(reason(away), "missing");

    let mounted = volumes.path("Disk 1");
    let found = relocate(&client, id, &mounted).await.unwrap();
    let place = &found.locations[0];
    assert_eq!((place.id, &place.missing), (Some(id), &None));
    assert_eq!(place.path, text(&mounted.join(NAME)));
    assert_eq!(place.accounts[0].instance, account);
    let taken = place.accounts[0].bytes.unwrap();
    assert!(place.accounts[0].needed_bytes.unwrap() > taken);

    work_becomes(&client, |work| {
        work.status.state == InstanceState::Stopped && work.status.disk_missing.is_none()
    })
    .await;
    assert_eq!(start(&client).await.unwrap().state, InstanceState::Running);

    // Its accounts run from there: not now.
    let busy = relocate(&client, id, &mounted).await.unwrap_err();
    assert_eq!(busy.code, ErrorCode::Busy);
    assert_eq!(busy.param("account"), Some("claude1"));
    daemon.stop().await;
}

#[tokio::test]
async fn only_the_place_itself_with_every_accounts_files_is_taken_for_it() {
    let volumes = Volumes::new();
    let disk = volumes.mount("Disk");
    let (daemon, client, account, id) = with_disk_on(&disk).await;
    let path = text(&disk.join(NAME));

    // An ordinary folder, and another place.
    let other = volumes.mount("Other");
    assert_eq!(reason(relocate(&client, id, &other).await), "not_here");
    assert_eq!(std::fs::read_dir(&other).unwrap().count(), 0);
    let marker = r#"{"format":1,"id":"5b1c3f0e-6a53-4f0e-9d5c-0c3f7f1f7a10","profile":"dev"}"#;
    let write = |marker: &str| {
        cm_platform::create_private_dir(&other.join(NAME)).unwrap();
        cm_instance::testing::write_location_marker(&other.join(NAME), marker);
    };
    write(marker);
    assert_eq!(reason(relocate(&client, id, &other).await), "not_here");

    // The same place without the account's files, such as a copy that was cut short.
    let marker = std::fs::read_to_string(disk.join(NAME).join("location.json")).unwrap();
    write(&marker);
    let error = relocate(&client, id, &other).await.unwrap_err();
    assert_eq!(error.param("reason"), Some("not_here"));
    assert_eq!(error.param("account"), Some("claude1"));
    // Nor is a copy taken for a new place while the original is there.
    let copy = set_default(&client, to_folder(&other)).await;
    assert_eq!(reason(copy), "taken");
    assert!(!other.join(NAME).join(account.to_string()).exists());

    let unknown = relocate(&client, DiskLocationId::generate(), &disk).await;
    assert_eq!(unknown.unwrap_err().code, ErrorCode::NotFound);
    assert_eq!(list(&client).await.locations[0].path, path);
    assert_eq!(start(&client).await.unwrap().state, InstanceState::Running);
    daemon.stop().await;
}

#[tokio::test]
async fn a_place_a_move_goes_to_is_not_pointed_at_again_meanwhile() {
    let volumes = Volumes::new();
    let disk = volumes.mount("Disk");
    let (daemon, client, _) = start_daemon(None).await;
    let chosen = set_default(&client, to_folder(&disk)).await.unwrap();
    let id = chosen.new_accounts.unwrap();
    let gate = stop_moves_at(daemon.daemon.paths.data_dir(), MovePoint::Waiting);
    client
        .call::<method::InstanceMoveDisk>(MoveDisk {
            instance: "Work".into(),
            to: DiskTarget::Location { id },
        })
        .await
        .unwrap();
    gate.reached().await;

    let refused = relocate(&client, id, &disk).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::DiskMoveInProgress);
    assert_eq!(refused.param("account"), Some("claude1"));

    gate.go_on();
    work_becomes(&client, |work| {
        work.status.state == InstanceState::Stopped && work.instance.disk_location == Some(id)
    })
    .await;
    let found = relocate(&client, id, &disk).await.unwrap();
    assert_eq!(found.locations[0].path, text(&disk.join(NAME)));
    daemon.stop().await;
}

#[tokio::test]
async fn disks_that_traded_names_are_both_found() {
    let volumes = Volumes::new();
    let (first, second) = (volumes.mount("First"), volumes.mount("Second"));
    let (daemon, client, _, id) = with_disk_on(&first).await;
    let both = set_default(&client, to_folder(&second)).await.unwrap();
    let other = both.new_accounts.unwrap();

    volumes.rename("First", "aside");
    volumes.rename("Second", "First");
    volumes.rename("aside", "Second");
    let shown = list(&client).await;
    assert!(shown.locations.iter().all(|place| place.missing.is_some()));

    let found = relocate(&client, id, &second).await.unwrap();
    let paths = found
        .locations
        .iter()
        .map(|place| (place.id.unwrap(), PathBuf::from(&place.path)))
        .collect::<Vec<_>>();
    assert_eq!(paths, [(id, second.join(NAME)), (other, first.join(NAME))]);
    assert!(found.locations.iter().all(|place| place.missing.is_none()));
    assert_eq!(start(&client).await.unwrap().state, InstanceState::Running);
    daemon.stop().await;
}

#[tokio::test]
async fn a_disk_that_goes_away_has_no_other_measured_again() {
    let volumes = Volumes::new();
    let (first, second) = (volumes.mount("First"), volumes.mount("Second"));
    let (daemon, client, _, _) = with_disk_on(&first).await;
    let mut events = client.subscribe(None).await.unwrap();
    set_default(&client, to_folder(&second)).await.unwrap();
    // Told when it is known, and again when it is the default.
    for _ in 0..2 {
        told(&mut events, |places| places.locations.len() == 2).await;
    }
    let next = create_instance(&client, "Next", None).await.instance;
    let known = list(&client).await;
    assert_eq!(known.locations[1].accounts[0].instance, next.id);

    let own = second.join(NAME).join(next.id.to_string());
    let file = own.join("grown");
    std::fs::create_dir(&own).unwrap();
    std::fs::write(&file, vec![1u8; 1 << 20]).unwrap();
    std::fs::File::open(&file).unwrap().sync_all().unwrap();
    volumes.rename("First", "away");
    let failed = start(&client).await.unwrap_err();
    assert_eq!(failed.code, ErrorCode::DiskMissing);
    let gone = told(&mut events, |places| places.locations[0].missing.is_some()).await;
    assert_eq!(gone.locations[0].available_bytes, None);
    assert_eq!(gone.locations[0].accounts[0].bytes, None);
    assert_eq!(gone.locations[1], known.locations[1], "its disk may sleep");
    assert_eq!(gone.new_accounts, known.new_accounts);

    volumes.rename("away", "First");
    let back = told(&mut events, |places| places.locations[0].missing.is_none()).await;
    assert!(back.locations[0].accounts[0].bytes.is_some());
    daemon.stop().await;
}
