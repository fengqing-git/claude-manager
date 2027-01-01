//! When the account's agy is installed, tried again and brought up to date.
//!
//! One task per boot (`spawn`) sees to it, from the moment the account has agy until it is taken
//! out or Linux stops. A failure is only told of: neither the boot nor anybody else waits.
//!
//! An earlier release that does as well goes on being used while the new one comes in beside it.
//! From then on whoever starts agy gets the new one; what runs goes on with the one it has, which
//! goes at a later look, once nothing runs from it (`files.sh`).

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;
use tokio::time::Instant;

use super::{Agy, AgyError, AgyInstall, files, install, works_with};
use crate::codex::{Ended, HEAD_START, its_turn};
use crate::error::{InstanceError, Result, chain};
use crate::install::{INSTALL_DEADLINE, pause_after};
use crate::machine::Machine;
use crate::provision::turned_healthy;
use crate::runtime::Inner;

/// As many as Codex gets.
const MAX_ATTEMPTS: u32 = 6;
/// Before another round of tries for a new release that nobody waits for.
const UPDATE_PAUSE: Duration = Duration::from_secs(60 * 60);

pub(crate) fn spawn(inner: &Arc<Inner>, machine: &Arc<Machine>) {
    let keeper = Keeper {
        inner: Arc::clone(inner),
        agy: Arc::clone(&inner.agy),
        machine: Arc::clone(machine),
    };
    tokio::spawn(async move {
        let tasks = keeper.machine.tasks.clone();
        tasks.run_until_cancelled(keeper.keep()).await;
        keeper.publish(AgyInstall::Waiting);
    });
}

struct Keeper {
    inner: Arc<Inner>,
    agy: Arc<Agy>,
    machine: Arc<Machine>,
}

impl Keeper {
    fn publish(&self, install: AgyInstall) {
        self.agy.publish(self.machine.generation, install);
    }

    async fn keep(&self) {
        let mut wanted = self.agy.wanted();
        loop {
            if wanted.wait_for(|is_wanted| *is_wanted).await.is_err() {
                return;
            }
            tokio::select! {
                () = self.look_after() => {}
                // It is being taken out: whatever runs here lets go.
                _ = wanted.wait_for(|is_wanted| !is_wanted) => {}
            }
            self.publish(AgyInstall::Waiting);
        }
    }

    /// Has it installed, however many tries that takes, and brought up to date.
    async fn look_after(&self) {
        let mut health = self.inner.net.health();
        let mut asked = self.agy.asked();
        loop {
            // A proxy that recovers while this round runs still starts the next one.
            health.borrow_and_update();
            match self.have_it(&mut asked).await {
                Ok(version) => {
                    self.publish(AgyInstall::Ready { version });
                    tokio::select! {
                        _ = asked.changed() => {}
                        never = self.update() => match never {},
                    }
                }
                // Linux is stopping, and this with it.
                Err(InstanceError::NotRunning | InstanceError::ShutDown) => {
                    std::future::pending::<()>().await;
                }
                Err(error) => {
                    let detail = why(&error);
                    self.inner.warn(format!("cannot install agy: {detail}"));
                    asked.borrow_and_update();
                    self.publish(AgyInstall::Failed { detail });
                    tokio::select! {
                        () = turned_healthy(&mut health) => {}
                        _ = asked.changed() => {}
                    }
                }
            }
        }
    }

    /// Puts our files in place, and the program unless one that does is there; its release.
    async fn have_it(&self, asked: &mut watch::Receiver<u64>) -> Result<String> {
        let found = self.put_files().await.unwrap_or_else(|error| {
            // First-time setup may cut it off by restarting sshd: they are put in place once more
            // below, where a failure counts.
            let (instance, error) = (self.inner.spec.id, chain(&error));
            tracing::warn!(%instance, %error, "cannot look for agy");
            None
        });
        if let Some(version) = found {
            return Ok(version);
        }
        its_turn(self.inner.state.subscribe(), HEAD_START).await?;
        // Linux must not stop for being idle meanwhile.
        let _hold = self.inner.activity.hold();
        self.fetch(Some(asked)).await?;
        let Some(version) = self.put_files().await? else {
            let why = "it is gone right after it was installed".into();
            return Err(AgyError::NotInstalled(why).into());
        };
        tracing::info!(instance = %self.inner.spec.id, %version, "agy is installed");
        Ok(version)
    }

    /// Brings the release this app goes with in beside an earlier one that is in use, however
    /// many tries that takes. Nobody waits for it, so what keeps it from coming is only noted,
    /// and Linux may stop for being idle meanwhile: the next boot goes on where this one stopped.
    async fn update(&self) -> Infallible {
        let mut health = self.inner.net.health();
        while !self.agy.is_up_to_date() {
            health.borrow_and_update();
            let delivery = async {
                its_turn(self.inner.state.subscribe(), HEAD_START).await?;
                self.fetch(None).await?;
                self.put_files().await
            };
            match delivery.await {
                Ok(Some(version)) => {
                    self.publish(AgyInstall::Ready { version });
                    if self.agy.is_up_to_date() {
                        break;
                    }
                }
                Ok(None) => self.agy.ask_again(),
                // Linux is stopping, and this with it.
                Err(InstanceError::NotRunning | InstanceError::ShutDown) => break,
                Err(error) => {
                    let (instance, error) = (self.inner.spec.id, chain(&error));
                    tracing::warn!(%instance, %error, "cannot update agy");
                }
            }
            tokio::select! {
                () = turned_healthy(&mut health) => {}
                () = tokio::time::sleep(UPDATE_PAUSE) => {}
            }
        }
        std::future::pending().await
    }

    /// Every file of ours that differs, as every boot checks them; the release in use, if this
    /// app works with it.
    async fn put_files(&self) -> Result<Option<String>> {
        let client = self.machine.connected_client().await?;
        let work = async move { files::write(&client).await };
        let installed = self.agy.in_turn(work).await?;
        Ok(installed.filter(|version| works_with(version)))
    }

    /// Downloads and unpacks it, with a few tries, each going on where the last one stopped.
    /// `asked`: by whoever waits for it, and is told how far it is; `None` when nobody does.
    async fn fetch(&self, mut asked: Option<&mut watch::Receiver<u64>>) -> Result<()> {
        let deadline = Instant::now() + INSTALL_DEADLINE;
        let mut attempt = 1;
        loop {
            let (why, has_received) = match self.attempt_once(deadline, asked.is_some()).await {
                Ok(Ended::Installed) => return Ok(()),
                Ok(Ended::Refused(why)) => return Err(AgyError::NotInstalled(why).into()),
                Ok(Ended::Stopped { why, has_received }) => (why, has_received),
                Ok(Ended::Lost(error)) | Err(error) => match error {
                    InstanceError::NotRunning | InstanceError::ShutDown => return Err(error),
                    // Linux is there, only the way to it was cut.
                    error => (chain(&error), true),
                },
            };
            let pause = pause_after(attempt);
            if attempt >= MAX_ATTEMPTS || Instant::now() + pause >= deadline {
                let detail = format!("{why} (attempt {attempt} of {MAX_ATTEMPTS})");
                return Err(AgyError::NotInstalled(detail).into());
            }
            if let Some(asked) = &mut asked {
                let seconds = pause.as_secs();
                self.inner.warn(format!(
                    "cannot install agy: {why}; trying again in {seconds} s"
                ));
                asked.borrow_and_update();
                // Nothing comes in at all: whoever waits hears of it now, not after the last try.
                if !has_received {
                    self.publish(AgyInstall::Failed { detail: why });
                }
                tokio::select! {
                    () = tokio::time::sleep(pause) => {}
                    _ = asked.changed() => {}
                }
            } else {
                tokio::time::sleep(pause).await;
            }
            attempt += 1;
        }
    }

    /// Dropped, it lets go at once; what it leaves running in Linux, the next one ends. It takes
    /// nobody's turn: minutes go by, in which the person can sign in already.
    async fn attempt_once(&self, deadline: Instant, is_awaited: bool) -> Result<Ended> {
        let delivery = self.agy.delivery();
        let _delivery = delivery.lock().await;
        // One that goes on where another stopped keeps saying how far that was.
        let is_told = matches!(*self.agy.install().borrow(), AgyInstall::Installing { .. });
        if is_awaited && !is_told {
            self.publish(AgyInstall::Installing { percent: None });
        }
        let client = self.machine.connected_client().await?;
        install::stop(&client).await?;
        let (agy, generation) = (Arc::clone(&self.agy), self.machine.generation);
        let progress = move |percent| {
            if is_awaited {
                let percent = Some(percent);
                agy.publish(generation, AgyInstall::Installing { percent });
            }
        };
        Ok(install::attempt(&client, self.machine.user.uid, deadline, progress).await)
    }
}

/// The reason alone: whoever reads it knows that it is about installing agy.
fn why(error: &InstanceError) -> String {
    match error {
        InstanceError::Agy(AgyError::NotInstalled(why)) => why.clone(),
        error => chain(error),
    }
}
