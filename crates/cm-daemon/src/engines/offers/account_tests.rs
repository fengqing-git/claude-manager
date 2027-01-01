use cm_instance::{CliLogin, PlaceSignIn, SignIns};
use jiff::Timestamp;

use super::*;
use crate::engines::choice::view;

const DESK: &str = "Desk@Example.com";
const OTHER: &str = "other@example.com";
const CLI: &str = "cli@example.com";

fn place(email: &str) -> PlaceSignIn {
    PlaceSignIn {
        login: CliLogin::Stored,
        kind: None,
        key: None,
        email: Some(email.to_owned()),
        has_ended: false,
        organization: None,
    }
}

/// An account whose Claude Code is signed in as `cli`, and in its second place as `second`, and
/// whose Claude Desktop is signed in as `desktop`.
fn status(cli: Option<&str>, second: Option<&str>, desktop: Option<&str>) -> InstanceStatus {
    let mut status = InstanceStatus::stopped(Timestamp::UNIX_EPOCH);
    status.engines = Some(Box::new(view(&SignIns {
        cli: cli.map(place).unwrap_or_default(),
        second: second.map(place),
        desktop: desktop.map(str::to_owned),
        ..SignIns::default()
    })));
    status
}

#[test]
fn only_a_sign_in_the_account_cannot_use_yet_is_asked_about() {
    let id = InstanceId::generate();
    // By name, and as whoever came back from the official page.
    let asked = |status: InstanceStatus, setting| {
        [Some(normalized(DESK)), UNKNOWN].map(|about| {
            askable(id, &status, setting, &about).map(|offer| (offer.engine, offer.email))
        })
    };
    let auto = ClaudeEngineSetting::Auto;
    let desk = Some((ClaudeEngine::Desktop, Some(DESK.to_owned())));
    let whoever = Some((ClaudeEngine::Cli, None));
    assert_eq!(
        asked(status(Some(OTHER), None, Some(DESK)), auto),
        [desk.clone(), None],
        "Claude Code's own sign-in stays"
    );
    assert_eq!(
        asked(status(None, None, Some(DESK)), auto),
        [desk.clone(), whoever.clone()]
    );
    assert_eq!(
        asked(status(None, None, None), auto),
        [None, whoever.clone()]
    );
    let switched = status(Some(OTHER), Some("studio@example.com"), Some(DESK));
    assert_eq!(
        asked(switched, ClaudeEngineSetting::Desktop),
        [desk.clone(), None],
        "authorized for the account Claude Desktop had before"
    );
    let mut ended = status(None, Some("desk@example.com"), Some(DESK));
    assert_eq!(asked(ended.clone(), auto), [None, None], "authorized");
    ended.engines.as_mut().unwrap().desktop.state = ClaudeEngineStanding::Ended;
    let [by_name, unnamed] = asked(ended, auto);
    assert_eq!(
        by_name.map(|(engine, _)| engine),
        Some(ClaudeEngine::Desktop)
    );
    assert_eq!(unnamed, whoever);

    for (nothing, why) in [
        (
            status(Some("desk@example.com"), None, Some(DESK)),
            "Claude Code works with it already",
        ),
        (
            status(Some(OTHER), Some("desk@example.com"), Some(DESK)),
            "authorized",
        ),
        (status(Some(OTHER), None, None), "nobody to ask about"),
        (
            status(Some(CLI), None, Some(OTHER)),
            "Claude Desktop is somebody else's",
        ),
        (
            InstanceStatus::stopped(Timestamp::UNIX_EPOCH),
            "never read yet",
        ),
    ] {
        assert_eq!(asked(nothing, auto), [None, None], "{why}");
    }
    for desktop in [Some(DESK), None] {
        assert_eq!(
            asked(status(None, None, desktop), ClaudeEngineSetting::Cli),
            [None, None],
            "the person chose Claude Code's own"
        );
    }
    assert_eq!(
        asked(status(None, None, None), ClaudeEngineSetting::Desktop),
        [None, None],
        "Claude Code's own would not serve its conversations"
    );
    let of_a_company: [fn(&mut InstanceStatus); 4] = [
        |status| status.monitored = true,
        |status| status.desktop_monitored = true,
        |status| status.copy_restricted = true,
        |status| status.copy_blocked = true,
    ];
    for mark in of_a_company {
        let mut seat = status(None, None, Some(DESK));
        mark(&mut seat);
        assert_eq!(asked(seat, auto), [None, None]);
    }
}

/// An account in which nobody is signed in to Claude Code.
struct Played {
    id: InstanceId,
    account: Account,
}

impl Played {
    /// Nor to Claude Desktop yet.
    fn new() -> Self {
        let mut played = Self::unseen();
        assert_eq!(played.looks(None), None);
        played
    }

    /// Before anybody looked whose Claude Desktop is.
    fn unseen() -> Self {
        Self {
            id: InstanceId::generate(),
            account: Account::default(),
        }
    }

    fn named(&self, email: &str) -> Option<EngineOffer> {
        Some(EngineOffer {
            instance: self.id,
            engine: ClaudeEngine::Desktop,
            email: Some(email.to_owned()),
        })
    }

    fn unnamed(&self) -> Option<EngineOffer> {
        Some(EngineOffer {
            instance: self.id,
            engine: ClaudeEngine::Cli,
            email: None,
        })
    }

    /// Claude Desktop is `desktop`'s, as far as anybody knows. Who is to be asked about.
    fn looks(&mut self, desktop: Option<&str>) -> Option<String> {
        self.looks_beside(None, desktop)
    }

    /// The same with Claude Code signed in as `cli`.
    fn looks_beside(&mut self, cli: Option<&str>, desktop: Option<&str>) -> Option<String> {
        let (id, status) = (self.id, status(cli, None, desktop));
        self.account
            .look(status.engines.as_deref().unwrap(), |about| {
                askable(id, &status, ClaudeEngineSetting::Auto, about)
            })
    }

    fn is_of(&mut self, email: &str) -> Option<String> {
        self.looks(Some(email))
    }

    /// The one who is to be asked about settled.
    fn settles(&mut self, email: &str) {
        let whom = Some(normalized(email));
        self.account.settle(whom.clone());
        let offer = self.named(email);
        self.account.settled(&whom, offer);
    }

    /// Somebody signs in to Claude Desktop as `email` and is asked about it.
    fn signs_in(&mut self, email: &str) {
        assert_eq!(self.is_of(email), Some(normalized(email)));
        self.settles(email);
        assert_eq!(self.account.asked, self.named(email));
    }

    /// Somebody comes back from the official page and is asked before anybody knows who.
    fn comes_back(&mut self) {
        assert!(self.account.returned(true));
        self.account.settle(UNKNOWN);
        assert!(!self.account.returned(true), "it settles already");
        let offer = self.unnamed();
        self.account.settled(&UNKNOWN, offer);
        assert_eq!(self.account.asked, self.unnamed());
    }

    fn declined(&self) -> Vec<Option<&str>> {
        self.account.declined.iter().map(Option::as_deref).collect()
    }
}

#[test]
fn who_was_signed_in_before_anybody_looked_is_no_news() {
    let mut played = Played::unseen();
    assert_eq!(played.is_of(DESK), None);
    assert_eq!(played.account.asked, None);
    played.signs_in(OTHER);
}

#[test]
fn whoever_comes_back_is_asked_about_also_where_an_account_was_known() {
    let mut played = Played::unseen();
    assert_eq!(played.is_of(DESK), None);
    assert!(!played.account.returned(false), "nothing may be asked");
    played.comes_back();
    assert_eq!(played.is_of(DESK), None, "nobody knows whether it is them");
    assert_eq!(played.account.asked, played.unnamed());
    // Somebody else's, as Claude Desktop then tells.
    assert_eq!(played.is_of(OTHER).as_deref(), Some(OTHER));
    played.settles(OTHER);
    assert_eq!(played.account.asked, played.named(OTHER));

    // Most likely the one who was put off by name.
    let mut played = Played::new();
    played.signs_in(DESK);
    played.account.decline(Some(normalized(DESK)));
    assert!(!played.account.returned(true));
    played.signs_in(OTHER);
}

#[test]
fn putting_off_a_sign_in_without_a_name_is_about_one_account_only() {
    let put_off = || {
        let mut played = Played::unseen();
        assert_eq!(played.is_of(DESK), None);
        played.comes_back();
        played.account.decline(UNKNOWN);
        assert_eq!(played.is_of(DESK), None);
        assert_eq!(played.declined(), [None], "of DESK or of anybody else");
        played
    };
    // Whoever shows next, after another start of the daemon too.
    for starts_again in [false, true] {
        let mut played = put_off();
        if starts_again {
            played.account = Account::kept(played.id, played.account.records());
            assert_eq!(played.is_of(DESK), None);
        }
        assert_eq!(played.is_of(OTHER), None);
        assert_eq!(played.declined(), [Some(OTHER)]);
        played.signs_in(DESK);
    }

    // Nobody else did until the next sign-in: it was the account of before.
    let mut played = put_off();
    assert!(!played.account.returned(true));
    assert_eq!(played.declined(), [Some("desk@example.com")]);
    played.signs_in(OTHER);
}

#[test]
fn a_sign_in_is_asked_about_once_until_somebody_answers() {
    let mut played = Played::new();
    played.signs_in(DESK);
    assert_eq!(
        played.is_of(DESK),
        None,
        "the same sign-in, looked at again"
    );
    assert_eq!(played.account.asked, played.named(DESK));
    played.account.decline(Some(normalized(DESK)));
    assert_eq!(played.account.asked, None);
    assert_eq!(played.is_of(DESK), None);

    played.signs_in(OTHER);
    assert_eq!(played.is_of(DESK), None, "put off for good");
    assert_eq!(played.account.asked, None, "nobody is OTHER any more");
    assert_eq!(played.declined(), [Some("desk@example.com")]);
}

#[test]
fn a_question_that_names_nobody_goes_on_by_name() {
    let mut played = Played::new();
    played.comes_back();
    assert!(!played.account.returned(true), "it waits already");
    assert_eq!(played.is_of(DESK).as_deref(), Some("desk@example.com"));
    assert_eq!(
        played.account.asked,
        played.unnamed(),
        "until the name settled"
    );
    played.settles(DESK);
    assert_eq!(played.account.asked, played.named(DESK));
}

#[test]
fn putting_off_a_sign_in_nobody_knew_is_about_the_name_it_gets() {
    let mut played = Played::new();
    played.comes_back();
    played.account.decline(UNKNOWN);
    assert_eq!(played.account.asked, None);
    assert_eq!(played.declined(), [None]);
    assert!(!played.account.returned(true));
    assert_eq!(played.is_of(DESK), None);
    assert_eq!(played.declined(), [Some("desk@example.com")]);
    played.signs_in(OTHER);
}

#[test]
fn an_answer_counts_while_the_question_changes_under_it() {
    // The name settles, and the person still sees the question without one.
    let mut played = Played::new();
    played.comes_back();
    assert!(played.is_of(DESK).is_some());
    let settling = played.account.settle(Some(normalized(DESK)));
    played.account.decline(UNKNOWN);
    assert!(settling.is_cancelled());
    let offer = played.named(DESK);
    played.account.settled(&Some(normalized(DESK)), offer);
    assert_eq!(played.account.asked, None);
    assert_eq!(played.declined(), [Some("desk@example.com")]);

    // The same when they go on with it instead.
    let mut played = Played::new();
    played.comes_back();
    assert!(played.is_of(DESK).is_some());
    let settling = played.account.settle(Some(normalized(DESK)));
    played.account.authorizing(ClaudeEngine::Cli, None);
    assert!(settling.is_cancelled());
    assert_eq!(played.account.asked, None);
    assert!(played.declined().is_empty());
    played.signs_in(OTHER);

    // They went on with it somewhere else: an answer that names nobody puts nobody off then.
    let mut played = Played::new();
    played.comes_back();
    played.account.authorizing(ClaudeEngine::Cli, None);
    played.account.decline(UNKNOWN);
    assert!(played.declined().is_empty());

    // The question has its name, and the answer comes from a window that did not show it yet.
    let mut played = Played::new();
    played.comes_back();
    assert!(played.is_of(DESK).is_some());
    played.settles(DESK);
    played.account.decline(UNKNOWN);
    assert_eq!(played.account.asked, None);
    assert_eq!(played.declined(), [Some("desk@example.com")]);
}

#[test]
fn authorizing_a_sign_in_ends_its_question_and_puts_nothing_off() {
    let mut played = Played::new();
    played.signs_in(DESK);
    played.account.authorizing(ClaudeEngine::Cli, None);
    assert_eq!(
        played.account.asked,
        played.named(DESK),
        "Claude Code's own"
    );
    played.account.authorizing(ClaudeEngine::Desktop, None);
    assert_eq!(played.account.asked, None);
    assert_eq!(played.is_of(DESK), None, "still the same sign-in");
    assert!(played.declined().is_empty());

    // Claude Desktop moves to another account meanwhile: that is another sign-in.
    assert!(played.is_of(OTHER).is_some());
    let settling = played.account.settle(Some(normalized(OTHER)));
    played
        .account
        .authorizing(ClaudeEngine::Desktop, Some(DESK));
    assert!(!settling.is_cancelled());
    played
        .account
        .authorizing(ClaudeEngine::Desktop, Some(OTHER));
    assert!(settling.is_cancelled());

    played.signs_in(DESK);

    // Whom it is for shows a moment after it starts: whoever is signed in, so also one that
    // still settles.
    let mut played = Played::new();
    assert!(played.is_of(DESK).is_some());
    let settling = played.account.settle(Some(normalized(DESK)));
    played.account.authorizing(ClaudeEngine::Desktop, None);
    assert!(settling.is_cancelled());
    played.signs_in(OTHER);
}

#[test]
fn a_sign_in_the_person_went_on_with_gets_no_second_question_by_name() {
    let mut played = Played::new();
    played.comes_back();
    played.account.authorizing(ClaudeEngine::Cli, None);
    assert_eq!(played.account.asked, None);
    assert_eq!(played.is_of(DESK), None);
    assert!(played.declined().is_empty());
    played.signs_in(OTHER);

    // Back from the official page once more: another sign-in, whoever it is.
    let mut played = Played::new();
    played.comes_back();
    played.account.authorizing(ClaudeEngine::Cli, None);
    played.comes_back();
    assert!(played.is_of(DESK).is_some());

    // The one who agreed is the account of before: the next one is news.
    let mut played = Played::unseen();
    assert_eq!(played.is_of(DESK), None);
    played.comes_back();
    played.account.authorizing(ClaudeEngine::Cli, None);
    assert_eq!(played.looks_beside(Some(DESK), Some(DESK)), None);
    assert!(played.looks_beside(Some(DESK), Some(OTHER)).is_some());

    // The account of before is authorized by name instead, from the settings say.
    for email in [None, Some(DESK)] {
        let mut played = Played::unseen();
        assert_eq!(played.is_of(DESK), None);
        played.comes_back();
        played.account.authorizing(ClaudeEngine::Desktop, email);
        assert_eq!(played.account.asked, None);
    }
}

#[test]
fn a_question_ends_with_its_reason() {
    let mut played = Played::new();
    played.signs_in(DESK);
    // Claude Code was signed in as the same.
    assert_eq!(played.looks_beside(Some(DESK), Some(DESK)), None);
    assert_eq!(played.account.asked, None);
    assert_eq!(played.is_of(DESK), None);
    assert_eq!(played.account.asked, None, "the same sign-in");

    let mut played = Played::new();
    played.comes_back();
    // Claude Code was signed in some other way.
    assert_eq!(played.looks_beside(Some(CLI), None), None);
    assert_eq!(played.account.asked, None);

    // Conversations can use the name it gets already, and it is no news once they cannot.
    let mut played = Played::new();
    played.comes_back();
    assert_eq!(played.looks_beside(Some(DESK), Some(DESK)), None);
    assert_eq!(played.account.asked, None);
    assert_eq!(played.looks_beside(Some(CLI), Some(DESK)), None);
    assert_eq!(played.account.asked, None);

    // The name turns out to be nothing to ask about.
    let mut played = Played::new();
    played.comes_back();
    assert!(played.is_of(DESK).is_some());
    let whom = Some(normalized(DESK));
    played.account.settle(whom.clone());
    played.account.settled(&whom, None);
    assert_eq!(played.account.asked, None);

    // Nothing to ask about yet: the question before it is over all the same.
    let mut played = Played::new();
    played.signs_in(OTHER);
    assert!(played.is_of(DESK).is_some());
    played.account.settle(whom.clone());
    played.account.goes_on_settling(&Some(OTHER.to_owned()));
    assert_eq!(played.account.asked, played.named(OTHER), "a late look");
    played.account.goes_on_settling(&whom);
    assert_eq!(played.account.asked, None);
    let offer = played.named(DESK);
    played.account.settled(&whom, offer);
    assert_eq!(played.account.asked, played.named(DESK));
}

#[test]
fn a_newer_sign_in_takes_the_place_of_one_that_settles() {
    let mut played = Played::new();
    assert!(played.is_of(DESK).is_some());
    let first = played.account.settle(Some(normalized(DESK)));
    assert!(played.is_of(OTHER).is_some());
    assert!(first.is_cancelled());
    played.account.settle(Some(normalized(OTHER)));
    let late = played.named(DESK);
    played.account.settled(&Some(normalized(DESK)), late);
    assert_eq!(played.account.asked, None);
    let offer = played.named(OTHER);
    played.account.settled(&Some(normalized(OTHER)), offer);
    assert_eq!(played.account.asked, played.named(OTHER));
}

#[test]
fn what_is_kept_is_whom_was_put_off_and_what_waits() {
    let mut played = Played::new();
    played.signs_in(OTHER);
    played.account.decline(Some(normalized(OTHER)));
    played.signs_in(DESK);
    let record = |email: &str, is_declined| EngineOfferRecord {
        email: Some(email.to_owned()),
        is_declined,
    };
    let records = played.account.records();
    assert_eq!(
        records,
        [record(OTHER, true), record("desk@example.com", false)]
    );

    played.account = Account::kept(played.id, records);
    assert_eq!(
        played.is_of(DESK),
        None,
        "asked before the daemon started again"
    );
    assert_eq!(played.account.asked, played.named(DESK));
    assert_eq!(played.is_of(OTHER), None, "put off before that");
    assert_eq!(played.account.asked, None);
}

#[test]
fn whoever_signed_in_while_the_daemon_started_again_is_asked_about() {
    let mut played = Played::new();
    played.comes_back();
    played.account = Account::kept(played.id, played.account.records());
    assert_eq!(played.looks(None), None);
    assert_eq!(played.account.asked, played.unnamed());
    played.signs_in(DESK);

    played.account = Account::kept(played.id, played.account.records());
    played.signs_in(OTHER);

    // The account known all along may not be the one that came back.
    played.account = Account::default();
    assert_eq!(played.is_of(DESK), None);
    played.comes_back();
    played.account = Account::kept(played.id, played.account.records());
    assert_eq!(played.is_of(DESK), None);
    assert_eq!(played.account.asked, played.unnamed());
}
