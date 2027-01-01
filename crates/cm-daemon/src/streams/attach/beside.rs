//! A terminal in which the account's agy goes on with a conversation that the app may have open
//! (`crate::chat::in_terminal`). It claims the conversation, the app's own program ends, and only
//! once that is gone does the terminal's begin. The hosts it was open in say meanwhile that it
//! goes on in a terminal, and are ready to take it up again as soon as that one is over, however
//! it ends.

use std::sync::Arc;
use std::time::Duration;

use cm_model::{Instance, InstanceId, Provider};
use cm_proto::{ApiError, ErrorCode, Program};
use futures::future::join_all;
use tokio::time::{Instant, sleep, timeout};

use crate::agy::conversations::take_in_within;
use crate::chat::in_terminal::TerminalClaim;
use crate::chat_host::Host;
use crate::conversations::is_at_work_here;
use crate::daemon::Daemon;

/// How long the app's own may take to end: its runner stops the turn first, then the program.
const END_WAIT: Duration = Duration::from_secs(15);
/// How long what it left running may then still have the conversation open in Linux.
const GONE_WITHIN: Duration = Duration::from_secs(10);
/// How long whoever goes back to the chat waits for what was said in the terminal.
const READ_WITHIN: Duration = Duration::from_secs(10);
const LOOK_AGAIN: Duration = Duration::from_millis(250);
/// The flags of `agy --help` that name a conversation; one dash does as well as two.
const GOES_ON_WITH: [&str; 3] = ["conversation", "resume", "r"];

pub(super) struct Beside {
    account: InstanceId,
    session: String,
    claim: Option<TerminalClaim>,
    stops_work: bool,
    /// Those that say where it goes on.
    hosts: Vec<Arc<Host>>,
}

/// The conversation that agy is to go on with, when its command line names one: agy takes the last.
/// It counts wherever it stands, as only agy knows which of its flags have a value of their own. A
/// claim nobody needed is over with the terminal; with one missed, words would be lost.
fn conversation_of(program: &Program) -> Option<String> {
    let Program::Shell { argv: Some(argv) } = program else {
        return None;
    };
    let (command, words) = argv.split_first()?;
    let name = command.rsplit('/').next();
    if name != Some(Provider::Antigravity.command()) {
        return None;
    }
    let mut named = None;
    for (at, word) in words.iter().enumerate() {
        let flag = word.strip_prefix("--").or_else(|| word.strip_prefix('-'));
        let (flag, session) = match flag.and_then(|flag| flag.split_once('=')) {
            Some((flag, session)) => (Some(flag), Some(session)),
            None => (flag, words.get(at + 1).map(String::as_str)),
        };
        let session = session.map(str::to_ascii_lowercase);
        if flag.is_some_and(|flag| GOES_ON_WITH.contains(&flag))
            && let Some(session) = session.filter(|id| cm_proto::chat::is_session_id(id))
        {
            named = Some(session);
        }
    }
    named
}

/// Claims the conversation that `program` goes on with in `instance`; nothing for any other
/// program. What the app has at work in it ends only where the person agreed (`stops_work`).
pub(super) async fn claim(
    daemon: &Daemon,
    instance: &Instance,
    program: &Program,
    stops_work: bool,
) -> Result<Option<Beside>, ApiError> {
    if !instance.has(Provider::Antigravity) {
        return Ok(None);
    }
    let Some(session) = conversation_of(program) else {
        return Ok(None);
    };
    let account = instance.id;
    let claim = daemon.chat.claim_for_terminal(account, &session).await?;
    let beside = Beside {
        account,
        session,
        claim: Some(claim),
        stops_work,
        hosts: Vec::new(),
    };
    beside.refuse_work(daemon).await?;
    Ok(Some(beside))
}

impl Beside {
    /// Refuses where the app has work under way in it that nobody agreed to end.
    async fn refuse_work(&self, daemon: &Daemon) -> Result<(), ApiError> {
        if !self.stops_work
            && let Some(live) = daemon.chat.live_session(self.account, &self.session)
            && live.host.lock().is_live()
            && is_at_work_here(&live).await
        {
            let why = "the app is at work on this conversation";
            return Err(in_use(why).with_param("atWork", true));
        }
        Ok(())
    }

    /// Ends what the app runs of it, and resolves once nothing in Linux has it open any more.
    pub(super) async fn let_go(&mut self, daemon: &Daemon) -> Result<(), ApiError> {
        // While the account started and agy was installed, somebody may have said more in it.
        self.refuse_work(daemon).await?;
        let all = &daemon.chat.surroundings.hosts;
        let mut running = all.running(&self.session);
        running.retain(|host| host.instance == self.account);
        // Its runner ends agy while the bridge is there; without one, agy lives a while longer.
        let ended = join_all(running.iter().map(|host| async {
            host.until_let_go().await;
            host.end_for_desktop();
            host.until_ended().await;
        }));
        if timeout(END_WAIT, ended).await.is_err() {
            tracing::warn!(instance = %self.account, "a conversation took too long to end for a terminal");
            return Err(still_open());
        }
        self.until_nobody_has_it(daemon).await?;
        for host in all.every().await {
            let is_of = running.iter().any(|ended| Arc::ptr_eq(ended, &host))
                || host.lock().is_of(&self.session);
            if host.instance == self.account && is_of {
                host.goes_on_in_terminal();
                self.hosts.push(host);
            }
        }
        tracing::info!(instance = %self.account, ended = running.len(), "a conversation goes on in a terminal");
        Ok(())
    }

    async fn until_nobody_has_it(&self, daemon: &Daemon) -> Result<(), ApiError> {
        let in_terminal = &daemon.chat.in_terminal;
        let deadline = Instant::now() + GONE_WITHIN;
        loop {
            let open = in_terminal
                .open_in_linux(self.account, &self.session)
                .await?;
            if !open.other && !open.terminal {
                return Ok(());
            }
            if Instant::now() >= deadline {
                tracing::warn!(instance = %self.account, terminal = open.terminal, "a conversation is open still, so no terminal goes on with it");
                return Err(still_open());
            }
            sleep(LOOK_AGAIN).await;
        }
    }

    /// The terminal is over: gives the conversation back once its agy is gone from Linux too, and
    /// what was said in it is here to be read. What cannot be read now is read later.
    pub(super) async fn give_back(self, daemon: &Arc<Daemon>) {
        if let Some(claim) = &self.claim {
            claim.give_back();
        }
        let is_over = daemon
            .chat
            .in_terminal
            .until_over(self.account, &self.session);
        if !is_over.await {
            tracing::warn!(instance = %self.account, "agy still has a conversation open after its terminal");
            return;
        }
        let read = take_in_within(daemon, self.account, &self.session, READ_WITHIN);
        if let Err(error) = read.await {
            tracing::warn!(instance = %self.account, %error, "what was said in a terminal is not here yet");
        }
    }
}

impl Drop for Beside {
    fn drop(&mut self) {
        // In this order: whoever hears that it is back may take it up at once.
        drop(self.claim.take());
        for host in &self.hosts {
            host.back_from_terminal();
        }
    }
}

fn in_use(why: &str) -> ApiError {
    ApiError::new(ErrorCode::ConversationInUse, why)
        .with_param("place", "linux")
        .with_param("provider", Provider::Antigravity.name())
}

fn still_open() -> ApiError {
    in_use("the conversation did not end in time")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SESSION: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
    const OTHER: &str = "1f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

    fn named(argv: &[&str]) -> Option<String> {
        conversation_of(&Program::Shell {
            argv: Some(argv.iter().map(|word| (*word).to_owned()).collect()),
        })
    }

    #[test]
    fn finds_the_conversation_agy_is_to_go_on_with() {
        let inline = format!("--conversation={SESSION}");
        let resume = format!("--resume={SESSION}");
        for argv in [
            vec!["agy", "--conversation", SESSION],
            vec!["agy", "-conversation", SESSION],
            vec!["agy", &inline],
            vec!["agy", "--conversation", &SESSION.to_ascii_uppercase()],
            vec!["agy", "--model=x", "--conversation", SESSION, "go on"],
            vec!["agy", "-r", SESSION],
            vec!["agy", "--resume", SESSION],
            vec!["agy", &resume],
            vec!["agy", "-p", "go on", "-r", SESSION],
            vec!["agy", "--add-dir", "/tmp", "--conversation", SESSION],
            vec!["agy", "--effort", "low", "--conversation", SESSION],
            vec!["agy", "-r", OTHER, "--resume", SESSION],
            vec!["/usr/local/bin/agy", &inline],
            vec!["./agy", "--conversation", SESSION],
            // agy may not take it here. Nobody can tell without its list of flags.
            vec!["agy", "tell me of", "--conversation", SESSION],
        ] {
            assert_eq!(named(&argv).as_deref(), Some(SESSION), "{argv:?}");
        }
    }

    #[test]
    fn any_other_program_takes_none() {
        for argv in [
            vec!["agy"],
            vec!["agy", "-c"],
            vec!["agy", "--conversation"],
            vec!["agy", "--conversation", "the last one"],
            // What the person says to it is no flag.
            vec!["agy", "tell me of", SESSION],
            vec!["agy", "--project", SESSION],
            vec!["codex", "--conversation", SESSION],
            vec!["not-agy", "--conversation", SESSION],
        ] {
            assert_eq!(named(&argv), None, "{argv:?}");
        }
        assert_eq!(conversation_of(&Program::Shell { argv: None }), None);
    }
}
