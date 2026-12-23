#![allow(clippy::unwrap_used)]

use std::sync::RwLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Instant;

use cm_model::Profile;
use cm_proto::{DiskMissingCause, ErrorCode};
use cm_store::DiskLocationRecord;
use tempfile::TempDir;

use super::super::tests::{account, empty};
use super::*;

/// Longer than anything here should take.
const SOON: Duration = Duration::from_secs(10);
const SHORT: Duration = Duration::from_millis(50);

fn record(path: &str) -> DiskLocationRecord {
    DiskLocationRecord {
        id: DiskLocationId::generate(),
        path: path.to_owned(),
        created_at: Timestamp::UNIX_EPOCH,
    }
}

fn known(records: &[&DiskLocationRecord]) -> Arc<Known> {
    let records = records.iter().map(|record| (*record).clone()).collect();
    Arc::new(Known(RwLock::new(records)))
}

fn location(record: &DiskLocationRecord) -> DiskLocation {
    DiskLocation {
        id: record.id.as_uuid(),
        root: record.path.clone().into(),
        profile: Profile::Dev,
    }
}

/// Disks of which one does not answer until it is woken.
struct Disks {
    looks: Arc<Looks>,
    begun: Arc<AtomicUsize>,
    wake: Option<mpsc::Sender<()>>,
}

impl Disks {
    /// Waits until a thread looks at the one that does not answer.
    async fn until_begun(&self) {
        let started = Instant::now();
        while self.begun.load(Ordering::SeqCst) == 0 {
            assert!(started.elapsed() < SOON);
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
}

/// `asleep` waits, and finds `then` at last; everything else is there.
fn disks(known: &Arc<Known>, asleep: &DiskLocationRecord, then: Sight) -> Disks {
    let (wake, sleeping) = mpsc::channel();
    let sleeping = Mutex::new(sleeping);
    let begun = Arc::new(AtomicUsize::new(0));
    let (count, asleep) = (Arc::clone(&begun), PathBuf::from(&asleep.path));
    let looks = Looks::with_read(Arc::clone(known), move |location, _| {
        if location.root != asleep {
            return Sight::default();
        }
        count.fetch_add(1, Ordering::SeqCst);
        // Nothing is sent: it ends when the test drops the other half.
        let _: Result<(), _> = sleeping.lock().unwrap().recv();
        then.clone()
    });
    Disks {
        looks: Arc::new(looks),
        begun,
        wake: Some(wake),
    }
}

#[tokio::test]
async fn everyone_waits_for_the_same_look_and_only_as_long_as_they_like() {
    let disk = record("/Volumes/Disk/Linux");
    let mut asleep = disks(&known(&[&disk]), &disk, Sight::default());
    let mut missing = asleep.looks.missing();
    let look = || asleep.looks.look(location(&disk), Vec::new(), SHORT);

    let started = Instant::now();
    let sights = futures::future::join_all([look(), look(), look()]).await;
    assert!(started.elapsed() < SOON);
    for sight in sights {
        assert_eq!(sight, Sight::away(Away::unanswered()));
    }
    assert_eq!(look().await, Sight::away(Away::unanswered()));
    asleep.until_begun().await;
    assert_eq!(asleep.begun.load(Ordering::SeqCst), 1, "one thread waits");
    let gap = missing.borrow_and_update()[&disk.id].place.clone().unwrap();
    assert_eq!(gap.cause, DiskMissingCause::Unreadable);
    assert_eq!(gap.path, disk.path);

    // Nobody waits any longer, and its answer still counts.
    asleep.wake.take();
    let back = tokio::time::timeout(SOON, missing.wait_for(Missing::is_empty)).await;
    assert!(back.unwrap().is_ok());
    assert!(asleep.looks.pending().is_empty());
}

#[tokio::test]
async fn who_cannot_wait_is_kept_from_a_disk_that_an_earlier_look_gave_up_on() {
    let disk = record("/Volumes/Disk/Linux");
    let mut locations = empty();
    locations.add(disk.clone()).await.unwrap();
    let asleep = disks(&locations.known, &disk, Sight::default());
    locations.looks = Arc::clone(&asleep.looks);
    let work = account(&locations, Some(disk.id)).await;

    let soon = || locations.find_soon(&work, SHORT);
    assert_eq!(soon().await, Ok(()), "it may only sleep");
    locations.look(disk.id, SHORT).await.unwrap();
    let refused = soon().await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::DiskMissing);
    assert_eq!(refused.param("reason"), Some("unreadable"));
    assert_eq!(refused.param("path"), Some(disk.path.as_str()));
}

#[tokio::test]
async fn a_disk_that_does_not_answer_holds_up_no_other() {
    let (disk, other) = (
        record("/Volumes/Disk/Linux"),
        record("/Volumes/Other/Linux"),
    );
    let asleep = disks(&known(&[&disk, &other]), &disk, Sight::default());
    let looks = Arc::clone(&asleep.looks);
    let sleeping = location(&disk);
    let waiting = tokio::spawn(async move { looks.look(sleeping, Vec::new(), SOON).await });
    asleep.until_begun().await;
    let sight = asleep.looks.look(location(&other), Vec::new(), SOON);
    let sight = tokio::time::timeout(SOON / 2, sight).await.unwrap();
    assert_eq!(sight, Sight::default());
    assert!(!waiting.is_finished());
    waiting.abort();
}

#[tokio::test]
async fn what_is_missing_is_told_once_and_keeps_its_time() {
    let disk = record("/Volumes/Disk/Linux");
    let seen = Arc::new(Mutex::new(Sight::away(Away::replaced())));
    let found = Arc::clone(&seen);
    let looks = Arc::new(Looks::with_read(known(&[&disk]), move |_, _| {
        found.lock().unwrap().clone()
    }));
    let mut missing = looks.missing();
    let look = || looks.look(location(&disk), Vec::new(), SOON);

    look().await;
    let first = missing.borrow_and_update()[&disk.id].place.clone().unwrap();
    assert_eq!(first.cause, DiskMissingCause::NotConnected);
    look().await;
    assert!(!missing.has_changed().unwrap(), "nothing new");

    *seen.lock().unwrap() = Sight::away(Away::unanswered());
    look().await;
    let second = missing.borrow_and_update()[&disk.id].place.clone().unwrap();
    assert_eq!(second.cause, DiskMissingCause::Unreadable);
    assert_eq!(second.since, first.since);

    // The disk is back without the files of one account.
    let account = InstanceId::generate();
    *seen.lock().unwrap() = Sight {
        place: None,
        accounts: BTreeMap::from([(account, Away::replaced())]),
    };
    look().await;
    let gaps = missing.borrow_and_update()[&disk.id].clone();
    assert_eq!(gaps.place, None);
    assert_eq!(gaps.accounts[&account].since, first.since);

    *seen.lock().unwrap() = Sight::default();
    look().await;
    assert!(missing.borrow_and_update().is_empty());
}

#[tokio::test]
async fn an_answer_about_where_the_location_was_does_not_count() {
    let mut disk = record("/Volumes/Disk/Linux");
    let known = known(&[&disk]);
    let mut asleep = disks(&known, &disk, Sight::away(Away::replaced()));
    asleep.looks.look(location(&disk), Vec::new(), SHORT).await;
    assert!(asleep.looks.missing().borrow().contains_key(&disk.id));

    "/Volumes/Disk 1/Linux".clone_into(&mut disk.path);
    let path = disk.path.clone();
    known.change(|known| known[0].path = path);
    let sight = asleep.looks.look(location(&disk), Vec::new(), SOON).await;
    assert_eq!(sight, Sight::default(), "it does not wait for the old path");
    assert!(asleep.looks.missing().borrow().is_empty());

    asleep.wake.take();
    let started = Instant::now();
    while !asleep.looks.pending().is_empty() {
        assert!(started.elapsed() < SOON);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(asleep.looks.missing().borrow().is_empty());
}

#[tokio::test]
async fn a_look_that_breaks_off_is_no_answer_and_does_not_keep_others_out() {
    let disk = record("/Volumes/Disk/Linux");
    let is_broken = Arc::new(AtomicUsize::new(1));
    let broken = Arc::clone(&is_broken);
    let looks = Arc::new(Looks::with_read(known(&[&disk]), move |_, _| {
        assert_eq!(broken.load(Ordering::SeqCst), 0, "broken off by the test");
        Sight::default()
    }));
    let look = || looks.look(location(&disk), Vec::new(), SOON);
    assert_eq!(look().await, Sight::away(Away::unanswered()));
    is_broken.store(0, Ordering::SeqCst);
    assert_eq!(look().await, Sight::default());
    assert!(looks.missing().borrow().is_empty());
}

#[test]
fn a_folder_gone_another_one_there_and_an_accounts_files_gone_are_told_apart() {
    let (disk, data) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let location = cm_instance::testing::disk_location(&disk.path().canonicalize().unwrap());
    let account = InstanceId::generate();
    let dir = InstanceDir::new(data.path(), account.as_uuid()).at(Some(location.clone()));
    let accounts = [(account, dir)];
    let own = accounts[0].1.root();
    assert_eq!(
        read(&location, &accounts),
        Sight::default(),
        "an account that never started has nothing there yet"
    );

    std::fs::create_dir_all(own).unwrap();
    std::fs::write(accounts[0].1.record(), "{}").unwrap();
    let sight = read(&location, &accounts);
    assert_eq!(sight.place, None);
    let gap = sight.accounts[&account].missing(&location.root, Timestamp::UNIX_EPOCH);
    assert_eq!(gap.cause, DiskMissingCause::FolderMissing);

    let other = DiskLocation {
        id: uuid::Uuid::new_v4(),
        ..location.clone()
    };
    assert_eq!(read(&other, &accounts), Sight::away(Away::replaced()));

    std::fs::remove_dir_all(&location.root).unwrap();
    let gone = read(&location, &accounts);
    let gap = gone
        .place
        .unwrap()
        .missing(&location.root, Timestamp::UNIX_EPOCH);
    assert_eq!(gap.cause, DiskMissingCause::FolderMissing);
}
