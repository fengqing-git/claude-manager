use serde_json::json;

use super::super::card::Lasts;
use super::super::samples::{at, chat, instance, read};
use super::*;

fn said(code: NoticeCode, params: &[(&str, &str)]) -> Notice {
    let mut notice = Notice::new(code, None);
    notice.params = params
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect();
    notice
}

#[test]
fn a_used_up_window_and_its_return_are_news_of_the_account() {
    let alert = |event| QuotaAlert {
        account: instance(),
        name: "Work".to_owned(),
        kind: "five_hour".to_owned(),
        event,
    };
    let until = "2026-12-22T14:00:00Z".parse().unwrap();
    let card = quota(&alert(AlertEvent::Reached { until }), &[], at());
    assert_eq!(card.lasts, Lasts::Passing);
    assert_eq!(card.notice.group, DeskNoticeGroup::Computer);
    assert_eq!(
        card.notice.body,
        DeskNoticeBody::QuotaReached {
            window: "five_hour".to_owned(),
            until,
        }
    );
    assert_eq!(card.notice.source.account.unwrap().id, instance());
    let restored = |waiting| DeskNoticeBody::QuotaRestored {
        window: "five_hour".to_owned(),
        waiting,
        is_desktop: false,
    };
    let card = quota(&alert(AlertEvent::Restored), &[], at());
    assert_eq!(card.notice.body, restored(None));
    assert!(matches!(card.notice.opens, DeskNoticePlace::Account { .. }));
    // What waits for it is said, and is where it leads.
    let kept = [(chat("one"), 2), (chat("two"), 1)];
    let card = quota(&alert(AlertEvent::Restored), &kept, at());
    assert_eq!(card.notice.body, restored(Some(3)));
    assert_eq!(
        card.notice.opens,
        DeskNoticePlace::Chat { chat: chat("one") }
    );
}

#[test]
fn the_end_of_a_limit_of_the_second_sign_in_is_news_of_the_conversation() {
    let entry = json!({"chat": chat("one"), "title": "one", "project": "/work",
        "updatedAt": at(), "state": "failed"});
    let over = LimitOver {
        entry: read(entry),
        window: "five_hour".to_owned(),
        waiting: 2,
    };
    let card = limit_over(&over, "Fix login", at());
    assert_eq!(card.lasts, Lasts::Passing);
    assert_eq!(
        card.notice.body,
        DeskNoticeBody::QuotaRestored {
            window: "five_hour".to_owned(),
            waiting: Some(2),
            is_desktop: true,
        }
    );
    assert_eq!(card.notice.source.chat.as_deref(), Some("Fix login"));
    assert_eq!(card.notice.source.account.unwrap().id, instance());
    let chat = chat("one");
    assert_eq!(card.notice.opens, DeskNoticePlace::Chat { chat });
}

#[test]
fn too_many_open_files_are_told_with_who_has_them() {
    let params = [
        ("open", "860"),
        ("limit", "1000"),
        ("percent", "86"),
        ("resumeBelow", "75"),
        ("programs", "node\nCode\u{200f} Helper\n"),
    ];
    let card = notice(&said(NoticeCode::OpenFilesLow, &params), at()).unwrap();
    assert_eq!(
        card.notice.body,
        DeskNoticeBody::FilesLow {
            percent: 86,
            open: 860,
            limit: 1000,
            resume_below: Some(75),
            programs: vec!["node".to_owned(), "Code Helper".to_owned()],
        }
    );
    assert_eq!(notice(&said(NoticeCode::OpenFilesLow, &[]), at()), None);
}

#[test]
fn a_member_s_quota_is_named_as_claude_code_names_it() {
    let params = [
        ("name", "Work"),
        ("window", "weekly"),
        ("percent", "95"),
        ("resetsAt", "2026-12-28T13:00:00Z"),
        ("holds", "true"),
        ("title", "Ship 1.0"),
    ];
    let mut told = said(NoticeCode::CrewQuotaNearlyFull, &params);
    told.instance = Some(instance());
    let card = notice(&told, at()).unwrap().notice;
    assert_eq!(
        card.body,
        DeskNoticeBody::QuotaNearlyFull {
            name: "Work".to_owned(),
            window: "seven_day".to_owned(),
            percent: 95,
            resets_at: Some("2026-12-28T13:00:00Z".parse().unwrap()),
            holds: true,
        }
    );
    assert_eq!(card.opens, DeskNoticePlace::Lineup);
    assert_eq!((card.source.goal, card.source.member), (None, None));

    told.code = NoticeCode::CrewLeadNearlyFull;
    let source = notice(&told, at()).unwrap().notice.source;
    assert_eq!(source.goal.as_deref(), Some("Ship 1.0"));
    assert!(source.member.unwrap().is_lead);
}

/// Told by the cards of what they remind of, or by the main window as before.
#[test]
fn other_events_are_no_news() {
    for code in [
        NoticeCode::CrewAskDue,
        NoticeCode::CrewTerminalWaits,
        NoticeCode::GitGuardFailed,
    ] {
        assert_eq!(notice(&said(code, &[("question", "q1")]), at()), None);
    }
}

#[test]
fn a_plugin_is_always_named_beside_its_words() {
    let said = PluginNotice {
        plugin: "0192f0c1-2345-7abc-8def-0123456789ab".to_owned(),
        slug: "quota-alert".to_owned(),
        name: "Quota alert".to_owned(),
        title: "Claude Manager".to_owned(),
        body: "Almost out".to_owned(),
        page: Some("main".to_owned()),
        at: at(),
    };
    let card = plugin(&said).notice;
    assert_eq!(card.group, DeskNoticeGroup::Plugin);
    assert_eq!(card.source.plugin.unwrap().name, "Quota alert");
    assert_eq!(
        card.body,
        DeskNoticeBody::Plugin {
            title: "Claude Manager".to_owned(),
            text: "Almost out".to_owned(),
        }
    );
    assert_eq!(
        card.opens,
        DeskNoticePlace::Plugin {
            plugin: said.plugin,
            page: said.page,
        }
    );
}
