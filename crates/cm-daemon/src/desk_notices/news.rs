//! What is told once: usage limits, this computer's own troubles, and plugins' notifications.

use std::collections::BTreeMap;

use cm_chat_proto::ChatRef;
use cm_model::InstanceId;
use cm_proto::{
    DeskNoticeBody, DeskNoticeGroup, DeskNoticeMember, DeskNoticePlace, DeskNoticePlugin,
    DeskNoticeSource, Notice, NoticeCode, PluginNotice,
};
use jiff::Timestamp;

use super::card::{Card, account};
use super::chats::source_of;
use super::sight::About;
use super::text;
use crate::chat::limit_over::LimitOver;
use crate::remote::accounts::{AlertEvent, QuotaAlert};

fn news(
    id: &str,
    at: Timestamp,
    source: DeskNoticeSource,
    body: DeskNoticeBody,
    opens: DeskNoticePlace,
) -> Card {
    Card::passing(id.to_owned(), DeskNoticeGroup::Computer, at, body, opens)
        .of(source, About::default())
}

fn of_account(instance: InstanceId) -> DeskNoticeSource {
    DeskNoticeSource {
        account: Some(account(instance)),
        ..DeskNoticeSource::default()
    }
}

/// An account's window was used up, or has room again: then it leads to the first of its
/// conversations with messages `kept` for it, if any.
pub(super) fn quota(alert: &QuotaAlert, kept: &[(ChatRef, u32)], at: Timestamp) -> Card {
    let window = alert.kind.clone();
    let account = DeskNoticePlace::Account {
        instance: alert.account,
    };
    let (body, opens) = match alert.event {
        AlertEvent::Reached { until } => (DeskNoticeBody::QuotaReached { window, until }, account),
        AlertEvent::Restored => {
            let waiting: u32 = kept.iter().map(|(_, count)| count).sum();
            let first = kept
                .first()
                .map(|(chat, _)| DeskNoticePlace::Chat { chat: chat.clone() });
            let waiting = (waiting > 0).then_some(waiting);
            let body = DeskNoticeBody::QuotaRestored {
                window,
                waiting,
                is_desktop: false,
            };
            (body, first.unwrap_or(account))
        }
    };
    news("quota", at, of_account(alert.account), body, opens)
}

/// A limit of an account's second sign-in is over, for the conversation called `title`, which
/// kept messages for it.
pub(super) fn limit_over(over: &LimitOver, title: &str, at: Timestamp) -> Card {
    let chat = &over.entry.chat;
    let body = DeskNoticeBody::QuotaRestored {
        window: over.window.clone(),
        waiting: Some(over.waiting),
        is_desktop: true,
    };
    let opens = DeskNoticePlace::Chat { chat: chat.clone() };
    news("quota", at, source_of(chat, title), body, opens)
}

/// The event `notice` as news, when it is any.
pub(super) fn notice(notice: &Notice, at: Timestamp) -> Option<Card> {
    let params = Params(&notice.params);
    match notice.code {
        NoticeCode::OpenFilesLow => Some(news(
            "files",
            at,
            DeskNoticeSource::default(),
            DeskNoticeBody::FilesLow {
                percent: params.number("percent")?,
                open: params.number("open")?,
                limit: params.number("limit")?,
                resume_below: params.number("resumeBelow"),
                programs: params
                    .text("programs")
                    .unwrap_or_default()
                    .lines()
                    .map(text::title)
                    .filter(|name| !name.is_empty())
                    .collect(),
            },
            DeskNoticePlace::App,
        )),
        NoticeCode::CrewQuotaNearlyFull | NoticeCode::CrewLeadNearlyFull => {
            let mut source = notice.instance.map(of_account).unwrap_or_default();
            let is_leads = notice.code == NoticeCode::CrewLeadNearlyFull;
            let name = text::title(params.text("name")?);
            if is_leads {
                source.goal = text::title_of(params.text("title"));
                source.member = Some(DeskNoticeMember {
                    name: name.clone(),
                    is_lead: true,
                    card: None,
                });
            }
            Some(news(
                "nearly_full",
                at,
                source,
                DeskNoticeBody::QuotaNearlyFull {
                    name,
                    window: claude_name(params.text("window")?).to_owned(),
                    percent: params.number("percent")?,
                    resets_at: params.text("resetsAt").and_then(|at| at.parse().ok()),
                    holds: params.text("holds") == Some("true"),
                },
                DeskNoticePlace::Lineup,
            ))
        }
        _ => None,
    }
}

/// Claude Code's name for a window of 協作's.
fn claude_name(window: &str) -> &str {
    match window {
        "weekly" => "seven_day",
        window => window,
    }
}

/// A plugin's own words, already plain (`cm_proto::PluginNotice`).
pub(super) fn plugin(said: &PluginNotice) -> Card {
    let source = DeskNoticeSource {
        plugin: Some(DeskNoticePlugin {
            id: said.plugin.clone(),
            slug: said.slug.clone(),
            name: text::title(&said.name),
        }),
        ..DeskNoticeSource::default()
    };
    Card::passing(
        format!("plugin:{}", said.plugin),
        DeskNoticeGroup::Plugin,
        said.at,
        DeskNoticeBody::Plugin {
            title: said.title.clone(),
            text: said.body.clone(),
        },
        DeskNoticePlace::Plugin {
            plugin: said.plugin.clone(),
            page: said.page.clone(),
        },
    )
    .of(source, About::default())
}

struct Params<'a>(&'a BTreeMap<String, String>);

impl<'a> Params<'a> {
    fn text(&self, key: &str) -> Option<&'a str> {
        self.0.get(key).map(String::as_str)
    }

    fn number(&self, key: &str) -> Option<u32> {
        self.text(key)?.parse().ok()
    }
}

#[cfg(test)]
#[path = "news_tests.rs"]
mod tests;
