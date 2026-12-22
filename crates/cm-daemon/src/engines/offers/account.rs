//! One account's question about a sign-in to its Claude Desktop: what may be asked, what waits for
//! an answer, and who was put off. It only keeps count: nothing is read, saved or told here.

use std::collections::BTreeSet;

use cm_model::{ClaudeEngineSetting, InstanceId};
use cm_proto::{ClaudeEngine, ClaudeEngineStanding, ClaudeEngines, EngineOffer, InstanceStatus};
use cm_store::EngineOfferRecord;
use tokio_util::sync::CancellationToken;

/// Whose sign-in, in lower case; [`UNKNOWN`] while nobody knows.
pub(super) type Whom = Option<String>;
pub(super) const UNKNOWN: Whom = None;

pub(super) fn normalized(email: &str) -> String {
    email.trim().to_lowercase()
}

fn whom(offer: &EngineOffer) -> Whom {
    offer.email.as_deref().map(normalized)
}

/// What may be asked about the sign-in of `about` as the account stands: nothing where Claude Code
/// works with Claude Desktop's account already, where the person chose Claude Code's own sign-in,
/// or of a company's seat.
pub(super) fn askable(
    instance: InstanceId,
    status: &InstanceStatus,
    setting: ClaudeEngineSetting,
    about: &Whom,
) -> Option<EngineOffer> {
    let engines = status.engines.as_deref()?;
    let is_seat = status.monitored
        || status.desktop_monitored
        || status.copy_restricted
        || status.copy_blocked;
    if is_seat || setting == ClaudeEngineSetting::Cli {
        return None;
    }
    let desktop = &engines.desktop;
    let (is_wanted, engine, email) = match about {
        Some(about) => {
            let is_it = desktop.email.as_deref().map(normalized).as_ref() == Some(about);
            let needs_one = matches!(
                desktop.state,
                ClaudeEngineStanding::NeedsAuthorization | ClaudeEngineStanding::Ended
            );
            (
                is_it && needs_one,
                ClaudeEngine::Desktop,
                desktop.email.clone(),
            )
        }
        // Whose it is only shows on the official page, which signs Claude Code itself in: never
        // in the place of another sign-in.
        None => {
            let is_free = engines.cli.state == ClaudeEngineStanding::SignedOut
                && desktop.state != ClaudeEngineStanding::Ready
                && setting == ClaudeEngineSetting::Auto;
            (is_free, ClaudeEngine::Cli, None)
        }
    };
    is_wanted.then_some(EngineOffer {
        instance,
        engine,
        email,
    })
}

#[derive(Default)]
pub(super) struct Account {
    /// Claude Desktop's account when it was last looked at; `None` before the first time.
    seen: Option<Whom>,
    /// A sign-in that settles before it is asked about.
    settling: Option<(Whom, CancellationToken)>,
    pub(super) asked: Option<EngineOffer>,
    /// Put off by the person.
    pub(super) declined: BTreeSet<Whom>,
    /// The person went on with a sign-in nobody knew the name of: its name is nothing to ask
    /// about any more.
    is_taken_up: bool,
}

impl Account {
    /// As an earlier daemon left it.
    pub(super) fn kept(instance: InstanceId, records: Vec<EngineOfferRecord>) -> Self {
        let mut account = Self::default();
        for EngineOfferRecord { email, is_declined } in records {
            if is_declined {
                account.declined.insert(email);
                continue;
            }
            // A question by name was about whoever was signed in then: anybody else is news.
            if email.is_some() {
                account.seen = Some(email.clone());
            }
            account.asked = Some(EngineOffer {
                instance,
                engine: match email {
                    Some(_) => ClaudeEngine::Desktop,
                    None => ClaudeEngine::Cli,
                },
                email,
            });
        }
        account
    }

    /// The account is signed in as `engines` say now; `askable` tells what may be asked about a
    /// sign-in. Who signed in to Claude Desktop, if that is to be asked about.
    pub(super) fn look(
        &mut self,
        engines: &ClaudeEngines,
        askable: impl FnOnce(&Whom) -> Option<EngineOffer>,
    ) -> Option<String> {
        let desktop = engines.desktop.email.as_deref().map(normalized);
        let is_ready = engines.desktop.state == ClaudeEngineStanding::Ready;
        // Whoever the person went on with without a name was this one: the next one is news.
        if is_ready {
            self.is_taken_up = false;
        }
        let before = self.seen.replace(desktop.clone());
        // What was there before anybody looked is no news.
        if before.is_some_and(|before| before != desktop) {
            self.stop_settling();
            if desktop.is_some() {
                // Put off while nobody knew whose the sign-in was: it was this one's.
                if self.declined.remove(&UNKNOWN) {
                    self.declined.insert(desktop.clone());
                }
                let is_taken_up = std::mem::take(&mut self.is_taken_up);
                if !is_ready && !is_taken_up && !self.declined.contains(&desktop) {
                    return desktop;
                }
                // Asked without a name, it was about this one.
                self.asked.take_if(|offer| offer.email.is_none());
            }
        }
        // It ends with its reason, unless a newer sign-in is about to take its place.
        if self.settling.is_none()
            && let Some(asked) = self.asked.as_ref().map(whom)
        {
            self.asked = askable(&asked);
        }
        None
    }

    /// The official page returned to Claude Desktop, and a sign-in nobody knows the name of may
    /// be asked about if `is_askable`. Whether it is to be.
    pub(super) fn returned(&mut self, is_askable: bool) -> bool {
        // Another sign-in than the one the person went on with.
        self.is_taken_up = false;
        let last = self.seen.clone().flatten();
        // Put off without a name, and no other name showed since: it was the account of before.
        if last.is_some() && self.declined.remove(&UNKNOWN) {
            self.declined.insert(last.clone());
        }
        // Most likely it is the account of before again.
        is_askable && self.waiting().is_none() && !self.declined.contains(&last)
    }

    /// Whom the latest question is about: one that settles comes after one that is asked.
    fn waiting(&self) -> Option<Whom> {
        let settling = self.settling.as_ref().map(|(whom, _)| whom.clone());
        settling.or_else(|| self.asked.as_ref().map(whom))
    }

    pub(super) fn settle(&mut self, whom: Whom) -> CancellationToken {
        self.stop_settling();
        let cancel = CancellationToken::new();
        self.settling = Some((whom, cancel.clone()));
        cancel
    }

    pub(super) fn stop_settling(&mut self) {
        if let Some((_, cancel)) = self.settling.take() {
            cancel.cancel();
        }
    }

    /// The sign-in of `whom` settled: `offer` is asked, in place of any question before it.
    pub(super) fn settled(&mut self, whom: &Whom, offer: Option<EngineOffer>) {
        // Else another one came, or somebody answered.
        if self
            .settling
            .take_if(|(settling, _)| settling == whom)
            .is_some()
        {
            self.asked = offer;
        }
    }

    /// Nothing may be asked about the sign-in of `whom` yet; what was asked before is over.
    pub(super) fn goes_on_settling(&mut self, whom: &Whom) {
        if self
            .settling
            .as_ref()
            .is_some_and(|(settling, _)| settling == whom)
        {
            self.asked = None;
        }
    }

    /// Ends the question, and the wait for one, about a sign-in that `is_it`; whether there was
    /// any.
    fn close(&mut self, is_it: impl Fn(&Whom) -> bool) -> bool {
        let is_settling = self
            .settling
            .as_ref()
            .is_some_and(|(settling, _)| is_it(settling));
        if is_settling {
            self.stop_settling();
        }
        let asked = self.asked.take_if(|offer| is_it(&whom(offer)));
        is_settling || asked.is_some()
    }

    /// Not now, for the question about `about` as the person saw it.
    pub(super) fn decline(&mut self, about: Whom) {
        // Its name may have become known while the question was on screen. Where nothing waits,
        // it was answered some other way: nobody is put off.
        let Some(known) = about.clone().map(Some).or_else(|| self.waiting()) else {
            return;
        };
        self.close(|whom| *whom == about || *whom == known);
        self.declined.insert(known);
    }

    /// `engine` is being authorized, for `email` once that is known: there is nothing left to ask
    /// about that sign-in.
    pub(super) fn authorizing(&mut self, engine: ClaudeEngine, email: Option<&str>) {
        match (engine, email.map(normalized)) {
            (ClaudeEngine::Cli, _) => {
                if self.close(Option::is_none) {
                    // Its name may have become known while the question was on screen.
                    self.is_taken_up = self.settling.is_none();
                    self.stop_settling();
                }
            }
            // Whoever Claude Desktop is signed in as.
            (ClaudeEngine::Desktop, None) => {
                self.close(|_| true);
            }
            (ClaudeEngine::Desktop, email) => {
                self.close(|whom| whom.is_none() || *whom == email);
            }
        }
    }

    pub(super) fn records(&self) -> Vec<EngineOfferRecord> {
        let declined = self.declined.iter().map(|email| EngineOfferRecord {
            email: email.clone(),
            is_declined: true,
        });
        let asked = self.asked.iter().map(|offer| EngineOfferRecord {
            email: whom(offer),
            is_declined: false,
        });
        declined.chain(asked).collect()
    }
}

#[cfg(test)]
#[path = "account_tests.rs"]
mod tests;
