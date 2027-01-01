//! An account's Antigravity at work in 協作, as each of the three kinds of phones reads it: one
//! that does not know it reads the task whole, by somebody it cannot name whose name it has.

use std::path::PathBuf;
use std::sync::Arc;

use cm_chat_proto::ChatRef;
use cm_remote::api::{CrewWorkerRef, KnownProviders};
use pretty_assertions::assert_eq;

use super::*;
use crate::crew::tests::{Fixture, fixture};
use crate::remote::testing::crew as sample;

const SESSION: &str = "0192f0c1-2345-7abc-8def-0123456789ef";

fn viewing(fixture: &Fixture, known: KnownProviders) -> View {
    View {
        crew: Arc::clone(&fixture.crew),
        home: PathBuf::from(sample::HOME),
        claude: AccountModels::default(),
        crew2: true,
        crew3: true,
        crew4: true,
        known,
    }
}

fn phones() -> [KnownProviders; 3] {
    let [claude, codex] = KnownProviders::FEWER;
    [claude, codex, KnownProviders::ALL]
}

/// The task but for who works on it is the very one a phone reads where Claude does.
#[tokio::test]
async fn a_task_is_read_whole_by_a_phone_that_does_not_know_who_works_on_it() {
    let fixture = fixture().await;
    let claudes = sample::task("t1a2b3", "working", "member");
    let mut task = claudes.clone();
    let account = claudes.worker.account().expect("an account's");
    task.worker = TeamMemberRef::Antigravity(account);
    for known in phones() {
        let view = viewing(&fixture, known);
        let mut read = view.task(&task);
        let who = if known == KnownProviders::ALL {
            CrewWorkerRef::Antigravity(super::account(account))
        } else {
            CrewWorkerRef::Unknown
        };
        assert_eq!((&read.worker, read.worker_name.as_str()), (&who, "Work"));
        let expected = view.task(&claudes);
        read.worker = expected.worker.clone();
        assert_eq!(read, expected, "{known:?}");
    }
}

/// Where the phone hears of the account by another agent it knows: of one with Antigravity alone,
/// as of one whose others nobody can name, only a phone that knows it.
#[tokio::test]
async fn what_it_said_opens_where_the_phone_hears_of_the_account() {
    let mut fixture = fixture().await;
    let claudes = sample::task("t1a2b3", "working", "member");
    let opened = |fixture: &Fixture, id: cm_model::InstanceId| {
        let mut task = claudes.clone();
        task.worker = TeamMemberRef::Antigravity(id);
        task.chat = Some(ChatRef {
            instance: account(id),
            session: SESSION.into(),
        });
        phones().map(|known| viewing(fixture, known).task(&task).chat.is_some())
    };
    for (has_claude, has_codex, opens) in [
        (true, false, [true, true, true]),
        (false, true, [false, true, true]),
        (true, true, [true, true, true]),
    ] {
        fixture.account_has(has_claude, has_codex).await;
        let said = format!("Claude {has_claude}, Codex {has_codex}");
        assert_eq!(opened(&fixture, fixture.account()), opens, "{said}");
    }
    let alone = claudes.worker.account().expect("an account's");
    assert_ne!(alone, fixture.account());
    assert_eq!(opened(&fixture, alone), [false, false, true]);
}
