use cm_chat_proto::EngineId;
use cm_model::{Color, Environment, Instance, InstanceId, InstanceName, Resources, Slot};
use cm_proto::{
    ApiError, DiskMissing, DiskMissingCause, DiskMoveStage, InstanceStatus, MailboxRenewal,
};
use cm_remote::api::QuotaState;
use jiff::Timestamp;

use super::*;

const EMAIL: &str = "work.account@example.com";

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + seconds).unwrap()
}

fn view(state: InstanceState) -> InstanceView {
    let mut status = InstanceStatus::stopped(at(0));
    status.state = state;
    InstanceView {
        instance: Instance {
            id: InstanceId::generate(),
            slot: Slot::FIRST,
            name: InstanceName::parse("Work").unwrap(),
            color: Color::ALL[3],
            proxy_id: Some(cm_model::ProxyId::generate()),
            environment: Environment {
                timezone: cm_model::Timezone::utc(),
                locale: cm_model::Locale::parse(cm_model::Locale::DEFAULT).unwrap(),
            },
            resources: Resources::DEFAULT,
            proxy_location_override: None,
            follow_proxy_region: Some(false),
            is_timezone_settled: true,
            hardware: cm_model::HardwareProfile::default(),
            share_sessions: false,
            sync_host_sessions: false,
            lan_access: false,
            claude_options: Vec::new(),
            task_limit: None,
            build_place: Default::default(),
            engine: Default::default(),
            claude_version: None,
            avatar: None,
            disk_location: None,
            sort_order: 0,
            created_at: at(0),
            updated_at: at(0),
        },
        status,
        proxy_hidden: false,
        managed: false,
    }
}

fn facts<'a>(view: &'a InstanceView, windows: &'a [UsageWindow]) -> Facts<'a> {
    Facts {
        view,
        proxy_name: Some("Tokyo".to_owned()),
        windows,
        work: HostWork {
            conversations: 2,
            working: 1,
            waiting: 1,
        },
        start_blocked: None,
        is_asking_to_sign_in: false,
        language: Language::ZhTw,
    }
}

#[test]
fn a_running_account_says_what_runs_and_who_it_is_masked() {
    let mut running = view(InstanceState::Running);
    running.status.signed_in_as = Some(EMAIL.to_owned());
    running.status.sessions = 5;
    running.status.proxy_health = Some(ProxyHealth::Degraded);
    let summary = summary_of(&facts(&running, &[]));
    assert_eq!(summary.name, "Work");
    assert_eq!(summary.color_index, 3);
    assert_eq!(summary.run.state, AccountState::Running);
    assert_eq!(summary.run.needs_computer, None);
    assert_eq!(
        summary.work,
        Some(AccountWork {
            conversations: 2,
            working: 1,
            waiting: 1,
            sessions: 5
        })
    );
    assert_eq!(summary.identity.unwrap().masked, "w•••@example.com");
    let proxy = summary.proxy.unwrap();
    assert_eq!(proxy.name.as_deref(), Some("Tokyo"));
    assert_eq!(proxy.health, ProxyState::Degraded);
    assert_eq!(summary.quota.state, QuotaState::Unknown);
    let json = serde_json::to_string(&summary_of(&facts(&running, &[]))).unwrap();
    assert!(
        !json.contains(EMAIL) && !json.contains("account@"),
        "{json}"
    );
}

#[test]
fn a_managed_seat_names_its_renewal_but_not_its_address_nor_its_proxy() {
    let mut managed = view(InstanceState::Stopped);
    managed.proxy_hidden = true;
    managed.managed = true;
    managed.status.renewal = Some(MailboxRenewal {
        email: "seat@company.example".to_owned(),
        expires_at: at(86_400),
        expired: false,
        days_left: 1,
        interval_minutes: 30,
        title: None,
        body: None,
    });
    let summary = summary_of(&facts(&managed, &[]));
    let proxy = summary.proxy.unwrap();
    assert!(proxy.is_managed && proxy.name.is_none());
    assert_eq!(proxy.health, ProxyState::Unknown);
    let renewal = summary.seat.unwrap().renewal.unwrap();
    assert_eq!((renewal.expires_at, renewal.days_left), (at(86_400), 1));
    let json = serde_json::to_string(&summary_of(&facts(&managed, &[]))).unwrap();
    assert!(!json.contains("seat@") && !json.contains("Tokyo"), "{json}");
}

#[test]
fn a_failed_start_and_a_refused_one_say_their_code_and_no_detail() {
    let error = ApiError::new(ErrorCode::ProxyNotSet, "/Users/me/secret path")
        .with_param("path", "/Users/me/secret");
    let failed = view(InstanceState::Failed {
        error: error.clone(),
    });
    let mut facts = facts(&failed, &[]);
    facts.start_blocked = Some(
        ApiError::new(ErrorCode::UpdateRequired, "update 0.1.99 at https://x")
            .with_param("version", "0.1.99"),
    );
    let summary = summary_of(&facts);
    assert_eq!(
        summary.run.state,
        AccountState::Failed {
            code: "proxy_not_set".to_owned()
        }
    );
    let fault = summary.run.error.unwrap();
    assert_eq!(fault.code, "proxy_not_set");
    let message = fault.message.unwrap_or_default();
    assert_eq!(message, "「Work」還沒有設定代理伺服器");
    let blocked = summary.start_blocked.unwrap();
    assert_eq!(blocked.code, "update_required");
    let json = serde_json::to_string(&summary_of(&facts)).unwrap();
    assert!(
        !json.contains("/Users") && !json.contains("https://"),
        "{json}"
    );
}

/// Phones have an error for neither, so the sentence is what tells people; where the disk is
/// stays here.
#[test]
fn an_account_whose_disk_moves_or_is_away_says_that_it_may_not_start() {
    const PLACE: &str = "/Volumes/T7/Claude Manager Linux";
    let moving = view(InstanceState::Moving {
        to: PLACE.to_owned(),
        stage: DiskMoveStage::Copying,
        stages: vec![DiskMoveStage::Copying],
    });
    let mut away = view(InstanceState::Stopped);
    away.status.disk_missing = Some(DiskMissing {
        path: PLACE.to_owned(),
        cause: DiskMissingCause::NotConnected,
        since: at(0),
        os_error: None,
    });
    for (account, code, words) in [
        (&moving, "disk_move_in_progress", "「Work」的沙箱正在搬移"),
        (&away, "disk_missing", "無法讀取「Work」的沙箱"),
    ] {
        let mut facts = facts(account, &[]);
        let summary = summary_of(&facts);
        assert_eq!(summary.run.state, AccountState::Stopped);
        let json = serde_json::to_string(&summary).unwrap();
        assert!(!json.contains("T7"), "{json}");
        let blocked = summary.start_blocked.unwrap();
        assert_eq!(blocked.code, code);
        assert_eq!(blocked.message.as_deref(), Some(words));
        facts.start_blocked = Some(ApiError::new(ErrorCode::UpdateRequired, ""));
        let blocked = summary_of(&facts).start_blocked.unwrap();
        assert_eq!(blocked.code, "update_required", "that is asked for first");
    }
    let stopped = view(InstanceState::Stopped);
    assert!(summary_of(&facts(&stopped, &[])).start_blocked.is_none());
}

#[test]
fn a_running_account_without_an_address_read_is_only_running() {
    let mut running = view(InstanceState::Running);
    running.status.setup = Some(SetupState::Done);
    let summary = summary_of(&facts(&running, &[]));
    assert_eq!(summary.run.state, AccountState::Running);
    assert_eq!(
        summary.run.needs_computer, None,
        "signed in with a key, say"
    );
    assert!(summary.identity.is_none());
}

#[test]
fn a_running_account_whose_claude_code_asks_to_sign_in_waits_for_the_computer() {
    let asking = |view: &InstanceView| {
        summary_of(&Facts {
            is_asking_to_sign_in: true,
            ..facts(view, &[])
        })
        .run
    };
    let mut running = view(InstanceState::Running);
    running.status.setup = Some(SetupState::Done);
    assert_eq!(asking(&running).needs_computer, Some(ComputerTask::SignIn));
    running.status.signed_in_as = Some(EMAIL.to_owned());
    assert_eq!(
        asking(&running).needs_computer,
        Some(ComputerTask::SignIn),
        "signing in again, as another account say"
    );
    let mut setting_up = view(InstanceState::Running);
    setting_up.status.setup = Some(SetupState::Pending);
    let run = asking(&setting_up);
    assert_eq!(run.needs_computer, None);
    assert_eq!(run.step, Some(StartStep::SettingUpClaude));
    let stopped = view(InstanceState::Stopped);
    assert_eq!(asking(&stopped).needs_computer, None);
    let mut broken = view(InstanceState::Running);
    broken.status.setup = Some(SetupState::Failed {
        error: ApiError::new(ErrorCode::Internal, "x"),
    });
    assert_eq!(asking(&broken).needs_computer, Some(ComputerTask::Setup));
    let starting = view(InstanceState::Starting {
        phase: BootPhase::WaitingForLinux,
    });
    let run = asking(&starting);
    assert_eq!(run.step, Some(StartStep::WaitingForLinux));
    assert_eq!(run.needs_computer, None);
}

#[test]
fn an_account_without_a_proxy_says_none() {
    let mut bare = view(InstanceState::Stopped);
    bare.instance.proxy_id = None;
    assert!(summary_of(&facts(&bare, &[])).proxy.is_none());
}

#[test]
fn the_phones_language_picks_the_sentences() {
    assert_eq!(language_of("zh-Hant-TW"), Language::ZhTw);
    assert_eq!(language_of("zh-HK"), Language::ZhTw);
    assert_eq!(language_of("zh-Hans"), Language::ZhCn);
    assert_eq!(language_of("ja-JP"), Language::Ja);
    assert_eq!(language_of("fr"), Language::En);
    let error = ApiError::new(ErrorCode::UpdateRequired, "");
    let none = std::collections::BTreeMap::new();
    let chinese = fault_of(&error, &none, Language::ZhTw).message.unwrap();
    let english = fault_of(&error, &none, Language::En).message.unwrap();
    assert_ne!(chinese, english);
    let named = ApiError::new(ErrorCode::ProxyNotSet, "").with_param("account", "/etc/passwd");
    assert_eq!(fault_of(&named, &none, Language::ZhTw).message, None);
    let names = std::collections::BTreeMap::from([("account".to_owned(), "Work".to_owned())]);
    assert_eq!(
        fault_of(&named, &names, Language::ZhTw).message.as_deref(),
        Some("「Work」還沒有設定代理伺服器")
    );
}

#[test]
fn a_row_carries_the_pictures_version_and_nothing_in_the_way_of_conversations() {
    let mut pictured = view(InstanceState::Running);
    pictured.instance.avatar = Some("0123456789abcdef".to_owned());
    let shown = summary_of(&facts(&pictured, &[]));
    assert_eq!(shown.avatar.as_deref(), Some("0123456789abcdef"));
    assert!(shown.chat_start_blocked.is_none());
    let bare = summary_of(&facts(&view(InstanceState::Stopped), &[]));
    assert!(bare.avatar.is_none() && bare.chat_start_blocked.is_none());
}

#[test]
fn an_account_with_two_sign_ins_says_each_with_its_address_masked() {
    let mut view = view(InstanceState::Stopped);
    assert_eq!(sign_ins_of(&view), [], "not read yet");
    let engines = serde_json::json!({
        "cli": {"state": "ready", "email": EMAIL},
        "desktop": {"state": "needs_authorization", "email": "second.login@example.com"},
        "auto": "cli",
    });
    let mut engines: cm_proto::ClaudeEngines = serde_json::from_value(engines).unwrap();
    view.status.engines = Some(Box::new(engines.clone()));
    let said = sign_ins_of(&view);
    assert_eq!(
        said.iter()
            .map(|one| (one.engine, one.state, one.is_in_use))
            .collect::<Vec<_>>(),
        [
            (EngineId::Cli, EngineStanding::Ready, true),
            (EngineId::Desktop, EngineStanding::NeedsAuthorization, false),
        ]
    );
    let written = serde_json::to_string(&said).unwrap();
    assert!(!written.contains("second.login") && !written.contains("work.account"));
    assert!(written.contains("s•••@example.com"), "{written}");
    engines.is_one_sign_in = true;
    view.status.engines = Some(Box::new(engines));
    assert_eq!(sign_ins_of(&view), [], "one sign-in is the summary's own");
}
