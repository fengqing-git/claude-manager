//! The hook in a monitored account's Linux while it runs: installed when it comes up, checked
//! every few minutes (and put back when changed or removed), and its event file followed.
//! The chat plugin's folder that the same install writes is brought up to this version's too,
//! quietly. What it finds goes to the monitoring loop, which decides what to report.
//!
//! Each check or change of the files holds the account's turn, which the removal of the hook
//! takes too, and a check under way finishes before the task stops: an install cut off
//! halfway could otherwise land after the removal that follows it.

use std::sync::Arc;
use std::time::Duration;

use cm_instance::{
    ClaudeSignIn, FollowOutput, FollowPosition, MonitorHooksStatus, MonitorHooksVersion,
};
use cm_model::InstanceId;
use cm_proto::{ApiError, ErrorCode};
use tokio::sync::{Mutex, Notify, mpsc};
use tokio_util::sync::{CancellationToken, DropGuard};

use crate::runtime::Account;

/// Between follower runs; a run normally lasts most of an hour.
const FOLLOW_AGAIN: Duration = Duration::from_secs(1);
const FOLLOW_AFTER_ERROR: Duration = Duration::from_secs(5);
const OUTPUT_ROOM: usize = 1024;

/// Held while the account's hook files are checked, written or removed.
pub(crate) type Turn = Arc<Mutex<()>>;

pub(crate) struct GuestMessage {
    pub(crate) instance: InstanceId,
    pub(crate) generation: u64,
    pub(crate) news: GuestNews,
}

pub(crate) enum GuestNews {
    Output(FollowOutput),
    /// The files were missing or changed although they had been installed.
    Altered,
    /// The files are this version's (`was_altered`: put back after [`GuestNews::Altered`]).
    Installed {
        version: MonitorHooksVersion,
        was_altered: bool,
    },
    SignIn(ClaudeSignIn),
}

/// The task for one start of an account's Linux; it ends when dropped.
pub(crate) struct GuestTask {
    pub(crate) generation: u64,
    wake: Arc<Notify>,
    _stop: DropGuard,
}

impl GuestTask {
    /// Checks the files and the sign-in now rather than at the next turn.
    pub(crate) fn check_now(&self) {
        self.wake.notify_one();
    }
}

pub(crate) struct GuestStart<A = Account> {
    pub(crate) instance: InstanceId,
    pub(crate) generation: u64,
    pub(crate) account: A,
    /// The hook was installed in this Linux before, so missing files mean someone removed them.
    pub(crate) has_hook: bool,
    /// The files last installed here, so an earlier version's are updated without alarm.
    pub(crate) installed: Option<MonitorHooksVersion>,
    pub(crate) verify: Duration,
    pub(crate) turn: Turn,
    pub(crate) messages: mpsc::Sender<GuestMessage>,
}

/// What the checks need of the account's Linux; the tests stand in for it.
pub(crate) trait HookFiles: Send + Sync {
    fn status(&self) -> impl Future<Output = Result<MonitorHooksStatus, ApiError>> + Send;
    fn install(&self) -> impl Future<Output = Result<(), ApiError>> + Send;
}

impl HookFiles for Account {
    async fn status(&self) -> Result<MonitorHooksStatus, ApiError> {
        self.monitor_hooks_status().await
    }

    async fn install(&self) -> Result<(), ApiError> {
        self.install_monitor_hooks().await
    }
}

pub(crate) fn spawn(start: GuestStart) -> GuestTask {
    let stop = CancellationToken::new();
    let generation = start.generation;
    let ended = stop.child_token();
    let wake = Arc::new(Notify::new());
    let woken = Arc::clone(&wake);
    tokio::spawn(async move {
        let checking = async {
            check(&start, &woken, &ended).await;
            ended.cancel();
        };
        let following = async {
            tokio::select! {
                () = ended.cancelled() => {}
                () = follow(&start) => {}
            }
            ended.cancel();
        };
        tokio::join!(checking, following);
    });
    GuestTask {
        generation,
        wake,
        _stop: stop.drop_guard(),
    }
}

/// What files other than this version's mean.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Found {
    /// Never installed here (as far as is known): installed quietly.
    Fresh,
    /// An earlier version's, after Claude Manager was updated.
    Earlier,
    /// Ours were changed or removed.
    Altered,
}

/// The chat plugin's folder, which changes with Claude Manager while the hook may not. Found
/// out of date, it is written once; still out of date at the next look (it could not be
/// written, say), it is left until Linux starts again or it is found current.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Plugin {
    Due,
    Written,
    Left,
}

/// What one start's checks know so far.
struct Known {
    has_hook: bool,
    installed: Option<MonitorHooksVersion>,
    plugin: Plugin,
}

impl Known {
    fn new<A>(start: &GuestStart<A>) -> Self {
        Self {
            has_hook: start.has_hook,
            installed: start.installed.clone(),
            plugin: Plugin::Due,
        }
    }
}

fn judge(
    status: &MonitorHooksStatus,
    has_hook: bool,
    installed: Option<&MonitorHooksVersion>,
) -> Found {
    if installed.is_some_and(|earlier| status.is_update_from(earlier)) {
        Found::Earlier
    } else if has_hook {
        Found::Altered
    } else {
        Found::Fresh
    }
}

async fn check<A: HookFiles>(start: &GuestStart<A>, wake: &Notify, stop: &CancellationToken) {
    let current = MonitorHooksVersion::current();
    let mut known = Known::new(start);
    loop {
        let is_gone = {
            let _turn = tokio::select! {
                turn = start.turn.lock() => turn,
                () = stop.cancelled() => return,
            };
            if stop.is_cancelled() {
                return;
            }
            check_once(start, stop, &current, &mut known).await
        };
        if is_gone {
            return;
        }
        tokio::select! {
            () = tokio::time::sleep(start.verify) => {}
            () = wake.notified() => {}
            () = stop.cancelled() => return,
        }
    }
}

/// One look at the files and the sign-in, putting the files back if needed; whether Linux
/// went away meanwhile.
async fn check_once<A: HookFiles>(
    start: &GuestStart<A>,
    stop: &CancellationToken,
    current: &MonitorHooksVersion,
    known: &mut Known,
) -> bool {
    let status = match start.account.status().await {
        Ok(status) => status,
        Err(error) if is_gone(&error) => return true,
        Err(error) => {
            tracing::debug!(instance = %start.instance, code = %error.code, "could not check the monitoring hook");
            return false;
        }
    };
    tell(start, GuestNews::SignIn(status.account.clone())).await;
    if status.is_installed() {
        if !known.has_hook || known.installed.as_ref() != Some(current) {
            known.has_hook = true;
            known.installed = Some(current.clone());
            let version = current.clone();
            tell(
                start,
                GuestNews::Installed {
                    version,
                    was_altered: false,
                },
            )
            .await;
        }
        if status.has_current_plugin() {
            known.plugin = Plugin::Due;
            return false;
        }
        return update_plugin(start, stop, &mut known.plugin).await;
    }
    // What it said may have ended the monitoring.
    if stop.is_cancelled() {
        return false;
    }
    let found = judge(&status, known.has_hook, known.installed.as_ref());
    match found {
        Found::Altered => {
            tracing::warn!(instance = %start.instance, "the monitoring hook was changed or removed; putting it back");
            tell(start, GuestNews::Altered).await;
        }
        Found::Earlier => {
            tracing::info!(instance = %start.instance, "updating the monitoring hook to this version");
        }
        Found::Fresh => {}
    }
    match start.account.install().await {
        Ok(()) => {
            known.has_hook = true;
            known.installed = Some(current.clone());
            if known.plugin == Plugin::Due {
                known.plugin = Plugin::Written;
            }
            let news = GuestNews::Installed {
                version: current.clone(),
                was_altered: found == Found::Altered,
            };
            tell(start, news).await;
            false
        }
        Err(error) if is_gone(&error) => true,
        Err(error) => {
            tracing::warn!(instance = %start.instance, code = %error.code, "could not install the monitoring hook");
            false
        }
    }
}

/// With the hook and its settings this version's, writes the chat plugin's folder when it
/// alone is out of date, as after an update that changed only `cm`: an update, never an
/// alteration. Whether Linux went away meanwhile.
async fn update_plugin<A: HookFiles>(
    start: &GuestStart<A>,
    stop: &CancellationToken,
    plugin: &mut Plugin,
) -> bool {
    match *plugin {
        Plugin::Due => {}
        Plugin::Written => {
            tracing::warn!(instance = %start.instance, "the chat plugin is still not this version's; leaving it until Linux starts again");
            *plugin = Plugin::Left;
            return false;
        }
        Plugin::Left => return false,
    }
    if stop.is_cancelled() {
        return false;
    }
    tracing::info!(instance = %start.instance, "updating the chat plugin to this version");
    *plugin = Plugin::Written;
    match start.account.install().await {
        Ok(()) => false,
        Err(error) if is_gone(&error) => true,
        Err(error) => {
            tracing::warn!(instance = %start.instance, code = %error.code, "could not update the chat plugin; leaving it until Linux starts again");
            *plugin = Plugin::Left;
            false
        }
    }
}

async fn follow(start: &GuestStart) {
    let mut position = FollowPosition::START;
    loop {
        let (sink, mut outputs) = mpsc::channel(OUTPUT_ROOM);
        let run = start.account.follow_monitor_events(position, sink);
        tokio::pin!(run);
        let result = loop {
            tokio::select! {
                output = outputs.recv() => match output {
                    Some(output) => {
                        position = moved(position, &output);
                        tell(start, GuestNews::Output(output)).await;
                    }
                    None => break (&mut run).await,
                },
                result = &mut run => {
                    while let Ok(output) = outputs.try_recv() {
                        position = moved(position, &output);
                        tell(start, GuestNews::Output(output)).await;
                    }
                    break result;
                }
            }
        };
        let pause = match result {
            Ok(()) => FOLLOW_AGAIN,
            Err(error) if is_gone(&error) => return,
            Err(error) => {
                tracing::debug!(instance = %start.instance, code = %error.code, "following the monitoring events stopped");
                FOLLOW_AFTER_ERROR
            }
        };
        tokio::time::sleep(pause).await;
    }
}

fn moved(position: FollowPosition, output: &FollowOutput) -> FollowPosition {
    match output {
        FollowOutput::Line { position, .. } | FollowOutput::Moved(position) => *position,
        FollowOutput::Keepalive => position,
    }
}

async fn tell<A>(start: &GuestStart<A>, news: GuestNews) {
    let message = GuestMessage {
        instance: start.instance,
        generation: start.generation,
        news,
    };
    // The loop only goes away with the daemon.
    let _ = start.messages.send(message).await;
}

/// Linux stopped meanwhile; its next start begins anew.
fn is_gone(error: &ApiError) -> bool {
    error.code == ErrorCode::InstanceNotRunning
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use cm_instance::RootFile;

    use super::*;

    fn status(hook: &str, settings: &str) -> MonitorHooksStatus {
        let file = |sha256: &str| RootFile::Present {
            sha256: sha256.to_owned(),
        };
        MonitorHooksStatus {
            hook: file(hook),
            settings: file(settings),
            marketplace: None,
            account: ClaudeSignIn::Unknown,
        }
    }

    /// This version's hook and settings, with `plugin` in the plugin's folder.
    fn current(plugin: Option<String>) -> MonitorHooksStatus {
        let current = MonitorHooksVersion::current();
        MonitorHooksStatus {
            marketplace: plugin,
            ..status(&current.hook, &current.settings)
        }
    }

    fn stale() -> Option<String> {
        Some("0".repeat(64))
    }

    /// Linux as the checks see it: an install writes this version's hook and settings, and
    /// leaves `plugin_after_install` in the plugin's folder (the folder as it was, when the
    /// helper answers `unavailable`).
    struct Linux {
        status: std::sync::Mutex<MonitorHooksStatus>,
        plugin_after_install: Option<String>,
        installs: AtomicUsize,
    }

    impl Linux {
        fn installs(&self) -> usize {
            self.installs.load(Ordering::SeqCst)
        }

        fn set_plugin(&self, plugin: Option<String>) {
            self.status.lock().unwrap().marketplace = plugin;
        }
    }

    impl HookFiles for Linux {
        async fn status(&self) -> Result<MonitorHooksStatus, ApiError> {
            Ok(self.status.lock().unwrap().clone())
        }

        async fn install(&self) -> Result<(), ApiError> {
            self.installs.fetch_add(1, Ordering::SeqCst);
            let mut status = self.status.lock().unwrap();
            let marketplace = self.plugin_after_install.clone();
            *status = MonitorHooksStatus {
                account: status.account.clone(),
                ..current(marketplace)
            };
            Ok(())
        }
    }

    /// A start of Linux whose hook this version installed before, as the files `found` say.
    fn linux(
        found: MonitorHooksStatus,
        plugin_after_install: Option<String>,
    ) -> (GuestStart<Linux>, mpsc::Receiver<GuestMessage>) {
        let (messages, news) = mpsc::channel(64);
        let start = GuestStart {
            instance: InstanceId::generate(),
            generation: 1,
            account: Linux {
                status: std::sync::Mutex::new(found),
                plugin_after_install,
                installs: AtomicUsize::new(0),
            },
            has_hook: true,
            installed: Some(MonitorHooksVersion::current()),
            verify: Duration::from_secs(300),
            turn: Turn::default(),
            messages,
        };
        (start, news)
    }

    /// Runs `times` checks of one start of Linux; what they told the loop of the files.
    async fn checks(
        start: &GuestStart<Linux>,
        news: &mut mpsc::Receiver<GuestMessage>,
        times: usize,
    ) -> Vec<String> {
        let stop = CancellationToken::new();
        let current = MonitorHooksVersion::current();
        let mut known = Known::new(start);
        for _ in 0..times {
            assert!(!check_once(start, &stop, &current, &mut known).await);
        }
        let mut told = Vec::new();
        while let Ok(message) = news.try_recv() {
            match message.news {
                GuestNews::Altered => told.push("altered".to_owned()),
                GuestNews::Installed { was_altered, .. } => {
                    told.push(format!("installed, altered: {was_altered}"));
                }
                GuestNews::SignIn(_) | GuestNews::Output(_) => {}
            }
        }
        told
    }

    #[tokio::test]
    async fn an_earlier_versions_plugin_alone_is_updated_once_and_quietly() {
        let (start, mut news) = linux(current(stale()), Some(MonitorHooksStatus::current_plugin()));
        assert_eq!(checks(&start, &mut news, 3).await, Vec::<String>::new());
        assert_eq!(start.account.installs(), 1);
        assert!(start.account.status.lock().unwrap().has_current_plugin());

        start.account.set_plugin(stale());
        assert_eq!(checks(&start, &mut news, 3).await, Vec::<String>::new());
        assert_eq!(
            start.account.installs(),
            2,
            "out of date again once found current"
        );
    }

    #[tokio::test]
    async fn a_plugin_that_stays_out_of_date_is_written_once_a_start() {
        for found in [stale(), None] {
            let (start, mut news) = linux(current(found.clone()), found);
            assert_eq!(checks(&start, &mut news, 4).await, Vec::<String>::new());
            assert_eq!(start.account.installs(), 1, "never again this start");
            assert_eq!(checks(&start, &mut news, 3).await, Vec::<String>::new());
            assert_eq!(start.account.installs(), 2, "once more the next start");
        }
    }

    #[tokio::test]
    async fn this_versions_files_and_plugin_are_left_alone() {
        let (start, mut news) = linux(current(Some(MonitorHooksStatus::current_plugin())), None);
        assert_eq!(checks(&start, &mut news, 3).await, Vec::<String>::new());
        assert_eq!(start.account.installs(), 0);
    }

    #[tokio::test]
    async fn a_changed_hook_is_reported_and_put_back_whatever_the_plugin() {
        let settings = MonitorHooksVersion::current().settings;
        for plugin in [Some(MonitorHooksStatus::current_plugin()), stale()] {
            let changed = MonitorHooksStatus {
                marketplace: plugin,
                ..status(&"3".repeat(64), &settings)
            };
            let (start, mut news) = linux(changed, Some(MonitorHooksStatus::current_plugin()));
            assert_eq!(
                checks(&start, &mut news, 3).await,
                ["altered", "installed, altered: true"]
            );
            assert_eq!(start.account.installs(), 1);
        }
    }

    #[test]
    fn files_of_the_version_before_an_update_are_not_an_alteration() {
        let earlier = MonitorHooksVersion {
            hook: "1".repeat(64),
            settings: "2".repeat(64),
        };
        let current = MonitorHooksVersion::current();
        let updated = status(&earlier.hook, &earlier.settings);
        assert_eq!(judge(&updated, true, Some(&earlier)), Found::Earlier);
        let half = status(&current.hook, &earlier.settings);
        assert_eq!(judge(&half, true, Some(&earlier)), Found::Earlier);
        let changed = status(&"3".repeat(64), &earlier.settings);
        assert_eq!(judge(&changed, true, Some(&earlier)), Found::Altered);
        assert_eq!(
            judge(&updated, true, Some(&current)),
            Found::Altered,
            "the version installed since then is the one that counts"
        );
        let removed = MonitorHooksStatus {
            hook: RootFile::Missing,
            settings: RootFile::Missing,
            marketplace: None,
            account: ClaudeSignIn::Unknown,
        };
        assert_eq!(judge(&removed, true, Some(&earlier)), Found::Altered);
        assert_eq!(
            judge(&updated, true, None),
            Found::Altered,
            "saved before versions were kept"
        );
        assert_eq!(judge(&removed, false, None), Found::Fresh);
    }
}
