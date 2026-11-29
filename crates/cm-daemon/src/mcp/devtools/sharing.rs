use super::*;
use cm_store::FolderRecord;
use tokio::sync::Semaphore;

static ROOT_CHECKS: Semaphore = Semaphore::const_new(8);

pub(super) async fn unchanged(
    expected: Arc<[Folder]>,
    cancel: &CancellationToken,
) -> io::Result<bool> {
    if cancel.is_cancelled() {
        return Err(io::ErrorKind::Interrupted.into());
    }
    if expected.is_empty() {
        return Ok(true);
    }
    limited_check(
        &ROOT_CHECKS,
        move || checked(&expected).as_slice() == expected.as_ref(),
        cancel,
    )
    .await
}

async fn limited_check(
    slots: &'static Semaphore,
    check: impl FnOnce() -> bool + Send + 'static,
    cancel: &CancellationToken,
) -> io::Result<bool> {
    let checking = async {
        let permit = slots.acquire().await.map_err(io::Error::other)?;
        tokio::task::spawn_blocking(move || {
            // A timed-out or cancelled caller cannot release an OS operation's slot early.
            let _permit = permit;
            check()
        })
        .await
        .map_err(io::Error::other)
    };
    tokio::select! {
        biased;
        () = cancel.cancelled() => Err(io::ErrorKind::Interrupted.into()),
        result = tokio::time::timeout(std::time::Duration::from_secs(5), checking) => {
            result.map_err(|error| io::Error::new(io::ErrorKind::TimedOut,error))?
        }
    }
}

/// The shared folders the browser's DevTools server may read. Node's permissions can't leave a
/// folder out, so a shared folder that holds Claude Manager's own folders is not given.
pub(super) fn permitted(folders: &[Folder], rules: &cm_platform::FolderRules) -> Vec<Folder> {
    checked(folders)
        .into_iter()
        .filter(|folder| {
            rules.check(&folder.path).is_ok() && !rules.contains_protected(Path::new(&folder.path))
        })
        .collect()
}

pub(super) fn checked(folders: &[Folder]) -> Vec<Folder> {
    folders
        .iter()
        .filter(|folder| {
            cm_platform::inspect_folder(Path::new(&folder.path)).is_ok_and(|info| {
                info.path == folder.path
                    && info.identity == folder.identity
                    && permission_path(Path::new(&folder.path)).is_ok()
            })
        })
        .cloned()
        .collect()
}

impl Service {
    pub(super) fn record_grants(&self, instance: InstanceId, folders: &[Folder]) {
        let mut connections = self
            .connections
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let granted = connections.grants.entry(instance).or_default();
        for folder in folders {
            if !granted.contains(folder) {
                granted.push(folder.clone());
            }
        }
    }

    pub(in crate::mcp) fn revoke_sharing(&self, records: &[FolderRecord]) {
        let mut connections = self
            .connections
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let revoked: Vec<_> = connections
            .grants
            .iter()
            .filter_map(|(account, folders)| {
                folders
                    .iter()
                    .any(|folder| {
                        !records.iter().any(|record| {
                            record.instances.contains(account) && record.folder == *folder
                        })
                    })
                    .then_some(*account)
            })
            .collect();
        for account in revoked {
            connections.stop(account);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cm_model::{FolderId, FolderIdentity};

    fn folder() -> Folder {
        Folder {
            id: FolderId::generate(),
            path: "/fixture/shared".into(),
            identity: FolderIdentity {
                file_id: 1,
                birth_ns: 1,
            },
            created_at: jiff::Timestamp::UNIX_EPOCH,
        }
    }

    #[test]
    fn losing_a_shared_root_revokes_only_that_accounts_existing_and_pending_connections() {
        let service = Service::new(PathBuf::new());
        let first = InstanceId::generate();
        let second = InstanceId::generate();
        let shared = folder();
        let first_cancel = CancellationToken::new();
        let second_cancel = CancellationToken::new();
        let epoch = service.epoch(first);
        let _first = service
            .connected(first, epoch, first_cancel.clone())
            .unwrap();
        let _second = service
            .connected(second, service.epoch(second), second_cancel.clone())
            .unwrap();
        service.record_grants(first, std::slice::from_ref(&shared));
        service.record_grants(second, std::slice::from_ref(&shared));
        service.record_grants(first, &[]);
        service.revoke_sharing(&[FolderRecord {
            folder: shared,
            instances: vec![second],
            read_only: Vec::new(),
        }]);
        assert!(first_cancel.is_cancelled());
        assert!(!second_cancel.is_cancelled());
        assert!(
            service
                .connected(first, epoch, CancellationToken::new())
                .is_none()
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn newly_private_roots_cannot_be_granted_again_from_an_old_database_record() {
        let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let info = cm_platform::inspect_folder(temp.path()).unwrap();
        let shared = Folder {
            path: info.path,
            identity: info.identity,
            ..folder()
        };
        let rules = cm_platform::FolderRules::new(PathBuf::from("/Users/cm-devtools-fixture"), []);
        assert_eq!(permitted(std::slice::from_ref(&shared), &rules).len(), 1);
        let inside = rules
            .clone()
            .with_protected([PathBuf::from(&shared.path).join("app-data")]);
        assert!(permitted(std::slice::from_ref(&shared), &inside).is_empty());
        let rules = rules.with_protected([PathBuf::from(&shared.path)]);
        assert!(permitted(&[shared], &rules).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn replacing_a_shared_root_with_a_link_does_not_authorize_its_new_target() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("shared");
        let other = temp.path().join("private");
        std::fs::create_dir(&path).unwrap();
        std::fs::create_dir(&other).unwrap();
        let info = cm_platform::inspect_folder(&path).unwrap();
        let shared = Folder {
            path: info.path,
            identity: info.identity,
            ..folder()
        };
        assert_eq!(checked(std::slice::from_ref(&shared)).len(), 1);
        std::fs::rename(&path, temp.path().join("preserved")).unwrap();
        std::os::unix::fs::symlink(&other, &path).unwrap();
        assert!(checked(&[shared]).is_empty());
    }

    #[tokio::test]
    async fn cancelled_root_checks_do_not_acknowledge_even_an_empty_snapshot() {
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert_eq!(
            unchanged(Arc::from(Vec::<Folder>::new()), &cancel)
                .await
                .unwrap_err()
                .kind(),
            io::ErrorKind::Interrupted
        );
    }

    #[tokio::test(start_paused = true)]
    async fn cancelled_os_work_keeps_its_slot_and_queued_checks_time_out_without_spawning() {
        static SLOTS: Semaphore = Semaphore::const_new(1);
        let (release, blocking) = std::sync::mpsc::channel();
        let (started, running) = tokio::sync::oneshot::channel();
        let (finished, done) = tokio::sync::oneshot::channel();
        let cancel = CancellationToken::new();
        let first = tokio::spawn({
            let cancel = cancel.clone();
            async move {
                limited_check(
                    &SLOTS,
                    move || {
                        let _ = started.send(());
                        let result = blocking.recv().is_ok();
                        let _ = finished.send(());
                        result
                    },
                    &cancel,
                )
                .await
            }
        });
        running.await.unwrap();
        cancel.cancel();
        assert_eq!(
            first.await.unwrap().unwrap_err().kind(),
            io::ErrorKind::Interrupted
        );
        assert_eq!(SLOTS.available_permits(), 0);
        let queued = tokio::spawn(async {
            limited_check(
                &SLOTS,
                || panic!("a saturated metadata worker must not start"),
                &CancellationToken::new(),
            )
            .await
        });
        tokio::task::yield_now().await;
        tokio::time::advance(std::time::Duration::from_secs(6)).await;
        assert_eq!(
            queued.await.unwrap().unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
        assert_eq!(SLOTS.available_permits(), 0);
        release.send(()).unwrap();
        done.await.unwrap();
        let reclaimed = SLOTS.acquire().await.unwrap();
        drop(reclaimed);
        assert_eq!(SLOTS.available_permits(), 1);
    }
}
