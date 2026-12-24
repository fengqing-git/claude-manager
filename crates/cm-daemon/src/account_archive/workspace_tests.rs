use cm_instance::testing::disk_location;
use cm_model::Profile;

use super::super::error::ArchiveError;
use super::*;

/// Free space that is enough for any export.
const PLENTY: u64 = u64::MAX;

/// A computer with a place for accounts' disks on another disk.
struct Computer {
    data: tempfile::TempDir,
    staging: PathBuf,
    place: DiskLocation,
}

impl Computer {
    fn new() -> Self {
        let data = tempfile::tempdir().unwrap();
        cm_platform::create_private_dir(data.path()).unwrap();
        let disk = data.path().join("Disk");
        std::fs::create_dir(&disk).unwrap();
        Self {
            staging: leftovers::staging(data.path()),
            place: disk_location(&disk),
            data,
        }
    }

    /// An account with its Linux disk in `place`, or in the data folder without one.
    fn account(&self, place: Option<&DiskLocation>) -> InstanceDir {
        let instances = self.data.path().join("instances");
        let account = InstanceDir::new(&instances, Uuid::new_v4()).at(place.cloned());
        cm_platform::create_private_dir(&account.vm()).unwrap();
        std::fs::write(account.disk(), vec![1u8; 1 << 20]).unwrap();
        account
    }

    /// The folder of an export of `account`, when `free` says what is free on the account's disk.
    fn workspace(
        &self,
        account: &InstanceDir,
        free: impl FnOnce(&Path) -> io::Result<u64> + Send + 'static,
    ) -> Result<Workspace> {
        let archive = self.data.path().join("account.cmaccount");
        create_with(&archive, account, &self.staging, |place| {
            has_room(place, account.disk(), Duration::from_secs(10), free)
        })
    }
}

/// The folder an export made its own in.
fn parent(workspace: &Workspace) -> &Path {
    workspace.path().parent().unwrap().parent().unwrap()
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn an_export_works_beside_the_copy_or_on_the_accounts_disk_or_in_the_data_folder() {
    let place = DiskLocation {
        id: Uuid::new_v4(),
        root: "/Volumes/T7/Claude Manager Linux".into(),
        profile: Profile::Prod,
    };
    let documents = Path::new("/Users/me/Documents");
    for has_room in [true, false] {
        assert_eq!(choose(None, None, |_| has_room), Parent::Data);
        for place in [None, Some(&place)] {
            assert_eq!(
                choose(Some(documents), place, |_| has_room),
                Parent::Destination(documents)
            );
        }
    }
    assert_eq!(choose(None, Some(&place), |_| true), Parent::Place(&place));
    assert_eq!(choose(None, Some(&place), |_| false), Parent::Data);
}

#[test]
fn an_export_works_on_the_accounts_disk_only_while_that_says_it_has_the_room() {
    let computer = Computer::new();
    let account = computer.account(Some(&computer.place));
    let needed = cm_instance::export_space_needed(&account.disk(), &computer.place.root).unwrap();
    for (free, expected) in [
        (Ok(PLENTY), &computer.place.root),
        (Ok(needed), &computer.place.root),
        (Ok(needed - 1), &computer.staging),
        (Ok(0), &computer.staging),
        (Err(io::ErrorKind::PermissionDenied), &computer.staging),
    ] {
        let workspace = computer
            .workspace(&account, move |_| free.map_err(io::Error::from))
            .unwrap();
        assert_eq!(parent(&workspace), expected, "{free:?} of {needed}");
    }
}

#[test]
fn an_export_does_not_wait_for_a_disk_that_never_says_how_full_it_is() {
    let computer = Computer::new();
    let account = computer.account(Some(&computer.place));
    let (answer, waiting) = mpsc::channel();
    let archive = computer.data.path().join("account.cmaccount");
    let workspace = create_with(&archive, &account, &computer.staging, |place| {
        has_room(
            place,
            account.disk(),
            Duration::from_millis(50),
            move |_| waiting.recv().map_err(io::Error::other),
        )
    })
    .unwrap();
    assert_eq!(parent(&workspace), computer.staging);
    let _ = answer.send(PLENTY);
}

/// Such as one that is failing: the account is exported to save it.
#[cfg(unix)]
#[test]
fn an_export_works_in_the_data_folder_when_the_accounts_disk_can_only_be_read() {
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;

    let computer = Computer::new();
    let account = computer.account(Some(&computer.place));
    let root = &computer.place.root;
    let before = names(root);
    let allow = |mode| std::fs::set_permissions(root, Permissions::from_mode(mode)).unwrap();
    allow(0o500);
    let workspace = computer.workspace(&account, |_| Ok(PLENTY));
    allow(0o700);

    let workspace = workspace.unwrap();
    assert_eq!(parent(&workspace), computer.staging);
    assert_eq!(names(root), before);
    let folder = workspace.path().parent().unwrap().file_name().unwrap();
    assert_eq!(names(&computer.staging), [folder.to_str().unwrap()]);
    drop(workspace);
    assert_eq!(names(&computer.staging), Vec::<String>::new());
}

#[test]
fn the_folder_of_an_export_is_private_and_goes_with_it() {
    let computer = Computer::new();
    for place in [None, Some(&computer.place)] {
        let account = computer.account(place);
        let before = names(&computer.place.root);

        let workspace = computer.workspace(&account, |_| Ok(PLENTY)).unwrap();

        let expected = place.map_or(&computer.staging, |place| &place.root);
        assert_eq!(parent(&workspace), expected);
        let root = workspace.path().parent().unwrap().to_owned();
        for folder in [root.as_path(), workspace.path()] {
            cm_platform::check_private_directory(folder).unwrap();
        }
        computer.place.check().unwrap();
        assert_eq!(
            names(&account.vm()),
            ["disk.img"],
            "the account's own folder"
        );
        let has_folder = names(&computer.staging)
            .iter()
            .any(|name| computer.staging.join(name).is_dir());
        assert_eq!(has_folder, place.is_none(), "in the data folder");

        std::fs::write(workspace.path().join("disk.img"), b"copy").unwrap();
        drop(workspace);
        assert!(!root.exists());
        assert_eq!(names(&computer.staging), Vec::<String>::new());
        assert_eq!(names(&computer.place.root), before);
    }
}

#[test]
fn an_export_makes_nothing_while_the_accounts_disk_is_away() {
    let computer = Computer::new();
    let account = computer.account(Some(&computer.place));
    let disk = computer.place.root.parent().unwrap();
    std::fs::rename(disk, disk.with_file_name("not connected")).unwrap();
    let failed = computer.workspace(&account, |_| Ok(PLENTY));
    assert!(matches!(failed, Err(ArchiveError::Io(_))));
    assert!(!disk.exists());
    assert!(!computer.staging.exists(), "nor in the data folder");

    // Another disk at the same path, with a folder of the same name.
    std::fs::create_dir(disk).unwrap();
    let other = disk_location(disk);
    assert_eq!(other.root, computer.place.root);
    assert!(computer.workspace(&account, |_| Ok(PLENTY)).is_err());
    assert_eq!(names(&other.root), ["location.json"]);
    assert!(!computer.staging.exists());
}

/// On Windows nothing on its way can be renamed while an export works in a folder.
#[cfg(unix)]
#[test]
fn what_an_export_leaves_on_a_disk_that_was_pulled_out_goes_once_that_is_back() {
    let computer = Computer::new();
    let account = computer.account(Some(&computer.place));
    let before = names(&computer.place.root);
    let workspace = computer.workspace(&account, |_| Ok(PLENTY)).unwrap();
    std::fs::write(workspace.path().join("disk.img"), b"copy").unwrap();
    let disk = computer.place.root.parent().unwrap();
    let away = disk.with_file_name("not connected");
    std::fs::rename(disk, &away).unwrap();
    drop(workspace);
    assert!(!disk.exists());
    std::fs::rename(&away, disk).unwrap();
    assert_ne!(names(&computer.place.root), before);

    let store = cm_store::Store::open_in_memory().unwrap();
    for clearing in leftovers::clear_at_start(&store, computer.data.path()) {
        clearing.join().unwrap();
    }

    assert_eq!(names(&computer.place.root), before);
    assert_eq!(names(&computer.staging), Vec::<String>::new());
}

#[test]
fn private_root_cleanup_preserves_a_replaced_directory() {
    let parent = tempfile::tempdir().unwrap();
    let path = parent.path().join("private");
    let root = PrivateRoot::create(&path).unwrap();
    #[cfg(windows)]
    let root = {
        let mut root = root;
        drop(root.handle.take());
        root
    };
    std::fs::rename(&path, parent.path().join("original")).unwrap();
    cm_platform::create_private_dir_new(&path).unwrap();
    drop(root);
    assert!(path.is_dir());
    assert!(parent.path().join("original").is_dir());
}

#[cfg(windows)]
#[test]
fn interrupted_conversions_are_discarded() {
    let data = tempfile::tempdir().unwrap();
    discard_conversions(data.path());
    let folder = data.path().join(CONVERSIONS).join("left");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("left-behind"), b"copy").unwrap();
    discard_conversions(data.path());
    assert!(!data.path().join(CONVERSIONS).exists());
}

#[cfg(windows)]
#[test]
fn workspace_uses_destination_volume_and_removes_only_its_own_directories() {
    let computer = Computer::new();
    let parent = computer.data.path();
    let existing = parent.join("existing-file");
    std::fs::write(&existing, b"keep").unwrap();
    for place in [None, Some(&computer.place)] {
        let chosen = choose(Some(parent), place, |_| true);
        let workspace = create_in(chosen, &computer.staging).unwrap();
        let private_root = workspace.path().parent().unwrap().to_owned();
        assert_eq!(private_root.parent(), Some(parent));
        cm_platform::check_private_directory(&private_root).unwrap();
        cm_platform::check_private_directory(workspace.path()).unwrap();
        let shared_pin = OpenOptions::new()
            .access_mode(1 | 0x80)
            .share_mode(3)
            .custom_flags(0x00200000 | 0x02000000)
            .open(&private_root)
            .unwrap();
        assert!(std::fs::rename(&private_root, parent.join("moved")).is_err());
        assert!(std::fs::rename(parent, parent.with_extension("moved")).is_err());
        drop(shared_pin);
        std::fs::write(workspace.path().join("owned-temporary"), b"temporary").unwrap();
        drop(workspace);
        assert!(!private_root.exists());
        assert_eq!(std::fs::read(&existing).unwrap(), b"keep");
        assert_eq!(names(&computer.staging), Vec::<String>::new());
    }
}

#[cfg(windows)]
#[test]
fn network_archive_keeps_unencrypted_staging_on_the_local_volume() {
    let computer = Computer::new();
    let archive = Path::new(r"\\server\share\archive.cmaccount");
    for place in [None, Some(&computer.place)] {
        let account = computer.account(place);
        let workspace = create_with(archive, &account, &computer.staging, |_| true).unwrap();
        let expected = place.map_or(&computer.staging, |place| &place.root);
        assert_eq!(parent(&workspace), expected);
    }
    assert!(!fixed_local_drive(Path::new(r"\\server\share")));
}
