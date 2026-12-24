//! File work on a disk that hangs. Whoever waits for it gives up after a while and goes on
//! without it. From then on the work begins no change any more; but the one it hangs in may still
//! be made, so nobody else touches the folders of that account before the work ends.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_model::InstanceId;
use tokio_util::sync::CancellationToken;

use super::gate::{Gates, MovePoint};
use super::leftovers::{Kept, erase};
use super::place::{Place, is_taken};
use super::{blocking, files};
use crate::daemon::Daemon;
use crate::errors::Chain;
use crate::folder_move::rename_when_free;

/// How long deleting what a move left may keep the account. Then the account goes on, and the
/// rest is deleted once the disk answers.
pub(super) const REMOVING_LIMIT: Duration = Duration::from_secs(120);

/// The accounts with work that goes on though nobody waits for it. An account may have several,
/// each with what is cancelled once it ends.
#[derive(Debug, Default)]
pub(super) struct Outlasting(Mutex<Vec<(InstanceId, CancellationToken)>>);

impl Outlasting {
    fn works(&self) -> MutexGuard<'_, Vec<(InstanceId, CancellationToken)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn begin(&self, id: InstanceId) -> CancellationToken {
        let ended = CancellationToken::new();
        self.works().push((id, ended.clone()));
        ended
    }

    fn end(&self, ended: &CancellationToken) {
        let mut works = self.works();
        // Whoever waits for this looks again, and finds only what still goes on.
        ended.cancel();
        works.retain(|(_, work)| !work.is_cancelled());
    }

    /// One that is still about the account `id`.
    pub(super) fn of(&self, id: InstanceId) -> Option<CancellationToken> {
        let works = self.works();
        let work = works.iter().find(|(account, _)| *account == id);
        work.map(|(_, ended)| ended.clone())
    }
}

/// What file work asks before it changes anything.
#[derive(Debug, Clone, Default)]
pub(super) struct Permit {
    gates: Gates,
    given_up: CancellationToken,
}

impl Permit {
    /// Fails once nobody waits for the work any more.
    pub(super) fn ask(&self) -> io::Result<()> {
        if self.given_up.is_cancelled() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(())
    }

    /// [`Self::ask`], where tests can let the disk hang first.
    pub(super) fn ask_at(&self, point: MovePoint) -> io::Result<()> {
        self.gates.pass_blocking(point)?;
        self.ask()
    }

    /// Where tests can let the disk hang in a change that is made all the same.
    pub(super) fn made(&self, point: MovePoint) {
        let _ = self.gates.pass_blocking(point);
    }
}

/// Runs file work that changes folders of the account `id`, for no longer than `limit`. The caller
/// holds the account's update lock. Given up on, it is [`Kept::InWork`], and what it did all the
/// same is for `late` once it ends; so it is, with nothing done, while earlier work still goes on.
pub(super) async fn changing<T, L>(
    daemon: &Arc<Daemon>,
    id: InstanceId,
    limit: Duration,
    work: impl FnOnce(&Permit) -> Result<T, Kept> + Send + 'static,
    late: impl FnOnce(T) -> L + Send + 'static,
) -> Result<T, Kept>
where
    T: Send + 'static,
    L: Future<Output = ()> + Send + 'static,
{
    if let Some(ended) = daemon.disk_moves.late_work(id) {
        return Err(Kept::InWork(ended));
    }
    let permit = Permit {
        gates: Gates::of(daemon),
        given_up: CancellationToken::new(),
    };
    let given_up = permit.given_up.clone();
    let mut working = Box::pin(blocking(move || work(&permit)));
    let Ok(done) = tokio::time::timeout(limit, &mut working).await else {
        given_up.cancel();
        let ended = outlast(daemon, id, async move {
            if let Ok(done) = working.await {
                late(done).await;
            }
        });
        return Err(Kept::InWork(ended));
    };
    if done.is_err() && daemon.shutdown.is_cancelled() {
        return Err(Kept::Shutdown);
    }
    done
}

/// [`changing`] for `take`, which moves what a move left at `place` into the trash there and
/// answers what to erase. What it moves too late is erased as well, unless `is_left` says that it
/// is something else by then.
pub(super) async fn taking(
    daemon: &Arc<Daemon>,
    place: &Place,
    limit: Duration,
    take: impl FnOnce(&Permit) -> Result<Vec<PathBuf>, Kept> + Send + 'static,
    is_left: impl Fn(&Path) -> io::Result<bool> + Send + 'static,
) -> Result<Vec<PathBuf>, Kept> {
    let (gates, place) = (Gates::of(daemon), place.clone());
    let limit = gates.patience(limit);
    changing(daemon, place.account(), limit, take, move |trashed| {
        erase_late(gates, place, trashed, is_left)
    })
    .await
}

async fn erase_late(
    gates: Gates,
    place: Place,
    trashed: Vec<PathBuf>,
    is_left: impl Fn(&Path) -> io::Result<bool> + Send + 'static,
) {
    let account = place.account();
    match blocking(move || sort_out(&place, trashed, is_left)).await {
        Ok(left) => erase(gates, left).await,
        Err(error) => {
            tracing::warn!(instance = %account, error = %Chain(&error), "what a disk move left stays in the trash");
        }
    }
}

/// Those of `trashed` that nobody needs. Another computer may have started from one before its
/// disk answered: that one gets its name back. Blocks.
fn sort_out(
    place: &Place,
    trashed: Vec<PathBuf>,
    is_left: impl Fn(&Path) -> io::Result<bool>,
) -> io::Result<Vec<PathBuf>> {
    let mut left = Vec::new();
    for folder in trashed {
        if is_left(&folder)? {
            left.push(folder);
        } else if !is_taken(&place.home())? {
            rename_when_free(&folder, &place.home())?;
            files::flush_folder(place.parent())?;
            Kept::NotOurs(place.home()).log(place.account());
        }
    }
    Ok(left)
}

/// Lets file work go on that nobody waits for any more, as its disk does not answer. Answers what
/// is cancelled once it ends.
pub(super) fn outlast(
    daemon: &Arc<Daemon>,
    id: InstanceId,
    work: impl Future<Output = ()> + Send + 'static,
) -> CancellationToken {
    let ended = daemon.disk_moves.outlasting.begin(id);
    tracing::warn!(instance = %id, "a disk does not answer; what a move began there goes on without it");
    let (owned, token) = (Arc::clone(daemon), ended.clone());
    daemon.disk_moves.spawn(async move {
        tokio::select! {
            () = work => owned.disk_moves.outlasting.end(&token),
            () = owned.shutdown.cancelled() => {}
        }
    });
    ended
}

#[cfg(test)]
mod tests {
    use cm_instance::InstanceDir;
    use cm_instance::testing::disk_location;
    use cm_model::Profile;
    use cm_platform::Paths;

    use super::*;

    #[test]
    fn the_end_of_one_work_says_nothing_of_the_others() {
        let outlasting = Outlasting::default();
        let (id, other) = (InstanceId::generate(), InstanceId::generate());
        let (first, second) = (outlasting.begin(id), outlasting.begin(id));
        let theirs = outlasting.begin(other);

        outlasting.end(&first);
        assert!(first.is_cancelled() && !second.is_cancelled() && !theirs.is_cancelled());
        let left = outlasting.of(id).expect("the second still goes on");
        assert!(!left.is_cancelled());
        outlasting.end(&second);
        assert!(left.is_cancelled());
        assert!(outlasting.of(id).is_none());
        assert!(outlasting.of(other).is_some());
    }

    #[test]
    fn work_that_was_given_up_on_changes_nothing_more() {
        let permit = Permit::default();
        permit.ask().unwrap();
        permit.given_up.cancel();
        let refused = permit.ask().unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::TimedOut);
    }

    #[test]
    fn what_was_used_before_its_disk_answered_gets_its_name_back() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::with_root(Profile::Dev, dir.path().join("data"));
        let account = InstanceId::generate();
        let own = InstanceDir::new(&paths.instances_dir(), account.as_uuid());
        let there = own.at(Some(disk_location(dir.path())));
        let place = Place::new(account, there, &paths);
        let home = place.home();
        let trash = |content: &str| {
            cm_platform::create_private_dir(&home).unwrap();
            std::fs::write(home.join("disk.img"), content).unwrap();
            place.discard(&home).unwrap()
        };
        let is_left =
            |folder: &Path| Ok(std::fs::read_to_string(folder.join("disk.img"))? == "left");

        let trashed = vec![trash("left"), trash("used")];
        let left = sort_out(&place, trashed.clone(), is_left).unwrap();
        assert_eq!(left, trashed[..1]);
        assert!(!is_left(&home).unwrap());
        assert!(!trashed[1].exists());

        // Something else has its name by now.
        let used = dir.path().join("used");
        std::fs::create_dir(&used).unwrap();
        std::fs::write(used.join("disk.img"), "used").unwrap();
        assert!(
            sort_out(&place, vec![used.clone()], is_left)
                .unwrap()
                .is_empty()
        );
        assert!(used.join("disk.img").exists());
    }
}
