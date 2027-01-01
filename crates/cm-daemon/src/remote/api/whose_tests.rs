use std::sync::Mutex;

use cm_chat_proto::{ChatListEntry, ConversationState, Provider as Named};
use cm_remote::api::{
    AccountCodex, AccountProvider, ComputerPlatform, ComputerSummary, PhoneListEntry,
};

use super::*;
use crate::remote::testing::accounts::summary;
use crate::remote::testing::chats::{FakeMachine, entry};
use crate::remote::testing::machine::work;

fn id(byte: u8) -> InstanceId {
    InstanceId::from(uuid::Uuid::from_bytes([byte; 16]))
}

/// One with Claude alone, one with both and one with Codex alone.
fn accounts() -> [Account; 3] {
    let both = Account {
        id: id(2),
        name: "Both".to_owned(),
        codex: Some(CodexStanding::Ready),
        ..work()
    };
    let codex = Account {
        id: id(3),
        name: "Codex".to_owned(),
        has_claude: false,
        ..both.clone()
    };
    [work(), both, codex]
}

const BOTH: [PhoneFeature; 2] = [PhoneFeature::Codex, PhoneFeature::Antigravity];

/// The same, with Antigravity too; the one with Codex alone has it instead.
fn with_antigravity(standing: ProviderStanding) -> [Account; 3] {
    let mut all = accounts();
    all[2].codex = None;
    for account in &mut all {
        account.providers = vec![AccountProvider {
            provider: Named::Antigravity,
            standing,
        }];
    }
    all
}

fn ears(features: &[PhoneFeature]) -> Ears {
    ears_of(&accounts(), features)
}

fn ears_of(accounts: &[Account], features: &[PhoneFeature]) -> Ears {
    let machine = FakeMachine::default();
    machine.have(accounts.to_vec());
    let given = Granted::new(&[], &[], features, features);
    Ears::new(Arc::new(machine), Arc::new(Mutex::new(given)))
}

/// `account` as before there was Codex.
fn as_before(account: &Account) -> Account {
    Account {
        codex: None,
        ..account.clone()
    }
}

#[test]
fn an_older_phone_knows_accounts_by_their_claude() {
    let [claude, both, codex] = accounts();
    let older = ears(&[]);
    assert_eq!(older.check(claude.id), Ok(()));
    assert_eq!(older.check(both.id), Ok(()));
    assert_eq!(older.check(codex.id), Err(no_account()));
    assert_eq!(older.check(id(9)), Ok(()), "one nobody read yet");
    assert_eq!(older.account(both.clone()), Some(as_before(&both)));
    assert_eq!(older.account(codex), None);

    let newer = ears(&[PhoneFeature::Codex]);
    for account in accounts() {
        assert_eq!(newer.check(account.id), Ok(()));
        assert_eq!(newer.account(account.clone()), Some(account));
    }
}

#[test]
fn an_overview_and_what_is_asked_of_one_account_leave_out_what_a_phone_does_not_hear_of() {
    let of = |id, has_claude| AccountSummary {
        id,
        has_claude,
        codex: Some(AccountCodex::default()),
        ..summary()
    };
    let overview = AccountsOverview {
        computer: ComputerSummary {
            name: "Studio".to_owned(),
            platform: ComputerPlatform::Mac,
            app_version: "0.1.72".to_owned(),
            is_keeping_awake: false,
        },
        accounts: vec![summary(), of(id(2), true), of(id(3), false)],
    };
    let told = AccountSummary {
        id: id(2),
        ..summary()
    };
    let (older, newer) = (ears(&[]), ears(&[PhoneFeature::Codex]));
    assert_eq!(
        older.overview(overview.clone()).accounts,
        [summary(), told.clone()]
    );
    assert_eq!(newer.overview(overview.clone()), overview);

    let detail = |id, has_claude| AccountDetail {
        account: Box::new(of(id, has_claude)),
        resources: None,
        sign_ins: Vec::new(),
    };
    let stopping = |id, has_claude| AccountStop::Stopping {
        account: Box::new(of(id, has_claude)),
    };
    let heard = older
        .detail(detail(id(2), true))
        .map(|detail| *detail.account);
    assert_eq!(heard, Ok(told));
    assert_eq!(older.detail(detail(id(3), false)), Err(no_account()));
    assert_eq!(older.stop(stopping(id(3), false)), Err(no_account()));
    assert_eq!(
        newer.stop(stopping(id(3), false)),
        Ok(stopping(id(3), false))
    );
}

fn listed(account: &Account) -> ChatListEntry {
    let mut listed = entry(ConversationState::Idle, false);
    listed.chat.instance = account.id;
    listed
}

#[test]
fn a_page_of_conversations_is_of_the_accounts_a_phone_hears_of() {
    let page = || ChatListPage {
        live: accounts().iter().map(listed).collect(),
        recent: accounts().iter().rev().map(listed).collect(),
        cursor: Some("c".to_owned()),
    };
    let of = |entries: &[ChatListEntry]| -> Vec<InstanceId> {
        entries.iter().map(|entry| entry.chat.instance).collect()
    };
    let [claude, both, _] = accounts();
    let mut told = page();
    ears(&[]).chats(&mut told);
    assert_eq!(of(&told.live), [claude.id, both.id]);
    assert_eq!(of(&told.recent), [both.id, claude.id]);
    assert_eq!(told.cursor, page().cursor);

    let mut told = page();
    ears(&[PhoneFeature::Codex]).chats(&mut told);
    assert_eq!(told, page());
}

fn changed(account: &Account) -> ComputerEvent {
    ComputerEvent::AccountChanged {
        account: account.clone(),
    }
}

fn removed(account: &Account) -> ComputerEvent {
    ComputerEvent::AccountRemoved {
        account: account.id,
    }
}

#[test]
fn an_account_goes_and_comes_with_its_claude_for_an_older_phone() {
    let [_, both, codex] = accounts();
    let mut hearing = Hearing::new(ears(&[]));
    assert_eq!(hearing.hears(changed(&codex)), None, "never heard of");
    assert_eq!(hearing.hears(removed(&codex)), None);

    let told = changed(&as_before(&both));
    assert_eq!(hearing.hears(changed(&both)), Some(told.clone()));
    let without = Account {
        has_claude: false,
        ..both.clone()
    };
    assert_eq!(hearing.hears(changed(&without)), Some(removed(&both)));
    assert_eq!(hearing.hears(changed(&without)), None, "gone already");
    assert_eq!(hearing.hears(changed(&both)), Some(told));
    assert_eq!(hearing.hears(removed(&both)), Some(removed(&both)));
}

#[test]
fn a_phone_that_knows_codex_hears_everything_as_it_happens() {
    let [_, _, codex] = accounts();
    let mut hearing = Hearing::new(ears(&[PhoneFeature::Codex]));
    let entry = PhoneListEntry {
        listed: listed(&codex),
        asked_by: None,
    };
    let said = ComputerEvent::ChatListChanged { entry };
    for event in [changed(&codex), said.clone(), removed(&codex)] {
        assert_eq!(hearing.hears(event.clone()), Some(event));
    }
    assert_eq!(Hearing::new(ears(&[])).hears(said), None);
}

#[test]
fn a_new_conversation_is_with_whom_it_names_else_with_claude_where_there_is_one() {
    let [claude, both, codex] = accounts();
    for (account, asked, with) in [
        (Some(&claude), None, Provider::Claude),
        (Some(&both), None, Provider::Claude),
        (Some(&codex), None, Provider::Codex),
        (None, None, Provider::Claude),
        (Some(&both), Some(Named::Codex), Provider::Codex),
        (Some(&codex), Some(Named::Claude), Provider::Claude),
    ] {
        assert_eq!(settle(account, asked), with, "{account:?} {asked:?}");
    }
}

#[test]
fn a_new_conversation_that_would_only_end_with_why_does_not_begin() {
    let [claude, both, codex] = accounts();
    let refused = |problem| Err(blocked(both.id, problem));
    assert_eq!(
        check_can_begin(Some(&codex), Provider::Claude),
        Err(ApiError::Invalid {
            field: "provider".to_owned()
        })
    );
    assert_eq!(
        check_can_begin(Some(&claude), Provider::Codex),
        Err(blocked(claude.id, CodexProblem::NotInstalled))
    );
    assert_eq!(check_can_begin(None, Provider::Codex), Ok(()));
    for (standing, begins) in [
        (CodexStanding::Ready, Ok(())),
        (CodexStanding::SettingUp, Ok(())),
        (CodexStanding::Unread, Ok(())),
        (CodexStanding::Unknown, Ok(())),
        (CodexStanding::Failed, refused(CodexProblem::NotInstalled)),
        (CodexStanding::SignedOut, refused(CodexProblem::SignedOut)),
        (
            CodexStanding::SignInEnded,
            refused(CodexProblem::SignInEnded),
        ),
    ] {
        let account = Account {
            codex: Some(standing),
            ..both.clone()
        };
        let can_begin = |provider| check_can_begin(Some(&account), provider);
        assert_eq!(can_begin(Provider::Codex), begins, "{standing:?}");
        assert_eq!(can_begin(Provider::Claude), Ok(()), "{standing:?}");
        let stopped = Account {
            state: AccountState::Stopped,
            ..account
        };
        let started_first = check_can_begin(Some(&stopped), Provider::Codex);
        assert_eq!(started_first, Ok(()), "{standing:?}");
    }
}

#[test]
fn an_accounts_antigravity_is_told_only_to_a_phone_that_knows_it() {
    let all = with_antigravity(ProviderStanding::Ready);
    let [claude, both, alone] = &all;
    let without = |account: &Account| Account {
        providers: Vec::new(),
        ..account.clone()
    };
    for (features, told) in [
        (&[][..], [Some(claude.clone()), Some(as_before(both)), None]),
        (
            &[PhoneFeature::Codex],
            [Some(claude.clone()), Some(both.clone()), None],
        ),
    ] {
        let older = ears_of(&all, features);
        let told = told.map(|account| account.as_ref().map(without));
        assert_eq!(all.clone().map(|account| older.account(account)), told);
        assert_eq!(older.check(alone.id), Err(no_account()), "{features:?}");
        let mut hearing = Hearing::new(older);
        assert_eq!(hearing.hears(changed(alone)), None, "never heard of");
        assert_eq!(hearing.hears(removed(alone)), None);
        // It got Claude as well, and loses it again.
        let more = Account {
            has_claude: true,
            ..alone.clone()
        };
        let heard = hearing.hears(changed(&more));
        assert_eq!(heard, Some(changed(&without(&more))), "{features:?}");
        assert_eq!(hearing.hears(changed(alone)), Some(removed(alone)));
    }
    let newer = ears_of(&all, &BOTH);
    assert_eq!(newer.check(alone.id), Ok(()));
    for account in all {
        assert_eq!(newer.account(account.clone()), Some(account.clone()));
        let mut hearing = Hearing::new(ears_of(&[], &BOTH));
        assert_eq!(hearing.hears(changed(&account)), Some(changed(&account)));
    }
}

#[test]
fn a_new_conversation_with_antigravity_begins_only_where_it_can() {
    let [_, _, alone] = with_antigravity(ProviderStanding::Ready);
    assert_eq!(settle(Some(&alone), None), Provider::Antigravity);
    let [claude, both, _] = accounts();
    for account in [&claude, &both] {
        assert_eq!(
            settle(Some(account), Some(Named::Antigravity)),
            Provider::Antigravity
        );
        let missing = blocked_by(
            account.id,
            Provider::Antigravity,
            ProviderTrouble::NotInstalled,
        );
        assert_eq!(
            check_can_begin(Some(account), Provider::Antigravity),
            Err(missing)
        );
    }
    for (standing, problem) in [
        (ProviderStanding::Ready, None),
        (ProviderStanding::SettingUp, None),
        (ProviderStanding::Unread, None),
        (ProviderStanding::Unknown, None),
        (ProviderStanding::Failed, Some(ProviderTrouble::Failed)),
        (
            ProviderStanding::SignedOut,
            Some(ProviderTrouble::SignedOut),
        ),
        (
            ProviderStanding::SignInEnded,
            Some(ProviderTrouble::SignInEnded),
        ),
        (
            ProviderStanding::KeyRefused,
            Some(ProviderTrouble::KeyRefused),
        ),
        (
            ProviderStanding::Suspended,
            Some(ProviderTrouble::Suspended),
        ),
    ] {
        let [_, both, _] = with_antigravity(standing);
        let begins = problem.map_or(Ok(()), |problem| {
            Err(blocked_by(both.id, Provider::Antigravity, problem))
        });
        let can_begin = |provider| check_can_begin(Some(&both), provider);
        assert_eq!(can_begin(Provider::Antigravity), begins, "{standing:?}");
        assert_eq!(can_begin(Provider::Claude), Ok(()), "{standing:?}");
        assert_eq!(can_begin(Provider::Codex), Ok(()), "{standing:?}");
    }
}
