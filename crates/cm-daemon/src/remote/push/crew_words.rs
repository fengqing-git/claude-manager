//! The line a notification of 協作 shows on a phone that cannot word its kind itself, in the
//! phone's language, in the app's own words (`i18n/locales/<language>/crew.json`).

use cm_remote::{PushCrewNeed, PushMessage, PushMessageDetail, PushMessageKind};

use super::words::Language;

/// The line for `message` in `language`; `computer` is the name to show.
pub(crate) fn fallback(message: &PushMessage, language: &str, computer: &str) -> String {
    let language = Language::of(language);
    let crew = message.crew.as_ref();
    let need = crew.and_then(|crew| crew.need);
    let member = crew
        .and_then(|crew| crew.member.as_ref())
        .map(|member| member.text.as_str())
        .unwrap_or_default();
    let detail = match &message.detail {
        Some(PushMessageDetail::Question { first, .. }) => first.text.as_str(),
        Some(PushMessageDetail::Line { text }) => text.text.as_str(),
        _ => "",
    };
    let head = match message.kind {
        PushMessageKind::CrewTask => language.task(need, member, detail),
        PushMessageKind::CrewGoal => language.goal(need).to_owned(),
        PushMessageKind::CrewWorker => language.worker(need).to_owned(),
        _ => language.with(language.replied(), detail),
    };
    [head.as_str(), message.title.text.as_str(), computer]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

impl Language {
    fn with(self, head: &str, detail: &str) -> String {
        if detail.is_empty() {
            return head.to_owned();
        }
        let separator = if self == Self::English { ": " } else { "：" };
        format!("{head}{separator}{detail}")
    }

    fn task(self, need: Option<PushCrewNeed>, member: &str, question: &str) -> String {
        let is_question = need == Some(PushCrewNeed::Question);
        if !is_question || member.is_empty() {
            return match self {
                Self::TraditionalChinese | Self::SimplifiedChinese => "需要你",
                Self::Japanese => "あなたを待っています",
                Self::English => "Needs you",
            }
            .to_owned();
        }
        let head = match self {
            Self::TraditionalChinese | Self::SimplifiedChinese => {
                format!("{member}{}等你回答", space_after(member))
            }
            Self::Japanese => format!("{member}が回答を待っています"),
            Self::English => format!("{member} has a question"),
        };
        self.with(&head, question)
    }

    fn goal(self, need: Option<PushCrewNeed>) -> &'static str {
        use PushCrewNeed::{AskFirst, Authorize, GoalFolder, Landing, Menu};
        let words = match need {
            Some(AskFirst) => [
                "做好了，等你同意合併",
                "做好了，等你同意合并",
                "完成、取り込みの承認待ち",
                "Ready, waiting for your OK to land",
            ],
            Some(Menu) => [
                "終端機停在選單上，等你處理",
                "终端停在菜单上，等你处理",
                "ターミナルがメニューで止まっています",
                "The terminal is stuck on a menu",
            ],
            Some(Authorize) => [
                "監工要授權一次",
                "监工要授权一次",
                "監督は一度の承認が必要です",
                "The lead isn’t authorized yet",
            ],
            Some(GoalFolder) => [
                "等你同意使用資料夾",
                "等你同意使用文件夹",
                "フォルダの許可を待っています",
                "Waiting for your OK to use a folder",
            ],
            Some(Landing) => [
                "合不進去，等你處理",
                "合不进去，等你处理",
                "取り込めません。確認してください",
                "Can’t land: it needs you",
            ],
            _ => [
                "沒有監工能接，等你處理",
                "没有监工能接，等你处理",
                "引き受けられる監督がいません",
                "No lead can take it",
            ],
        };
        self.pick(words)
    }

    fn worker(self, need: Option<PushCrewNeed>) -> &'static str {
        use PushCrewNeed::{
            CannotStart, NeedsAuthorization, ProgramMissing, SignedOut, VersionNotAllowed,
        };
        let words = match need {
            Some(SignedOut) => [
                "要重新登入",
                "要重新登录",
                "再サインインが必要です",
                "Needs to sign in again",
            ],
            Some(NeedsAuthorization) => [
                "要授權一次",
                "要授权一次",
                "一度の承認が必要です",
                "Not authorized yet",
            ],
            Some(ProgramMissing) => [
                "找不到程式",
                "找不到程序",
                "プログラムが見つかりません",
                "Its program is not found",
            ],
            Some(VersionNotAllowed) => [
                "組織不允許這個版本",
                "组织不允许这个版本",
                "組織がこのバージョンを許可していません",
                "Its organization doesn’t allow this version",
            ],
            Some(CannotStart) => ["啟動不了", "启动不了", "起動できません", "Can’t start"],
            _ => [
                "現在不能用",
                "现在不能用",
                "今は使えません",
                "Can’t work now",
            ],
        };
        self.pick(words)
    }

    fn replied(self) -> &'static str {
        self.pick([
            "監工回覆了",
            "监工回复了",
            "監督が返信しました",
            "The lead replied",
        ])
    }

    fn pick(self, words: [&'static str; 4]) -> &'static str {
        match self {
            Self::TraditionalChinese => words[0],
            Self::SimplifiedChinese => words[1],
            Self::Japanese => words[2],
            Self::English => words[3],
        }
    }
}

/// Chinese words follow a Latin name after a space.
fn space_after(name: &str) -> &'static str {
    match name.chars().next_back() {
        Some(last) if last.is_ascii_alphanumeric() => " ",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use cm_remote::api::{NotificationPrefs, PhoneCapabilities};
    use cm_remote::{ComputerId, PushTarget, PushTrigger};
    use pretty_assertions::assert_eq;

    use super::*;

    fn line(trigger: PushTrigger<'_>, language: &str, is_detailed: bool) -> String {
        let capabilities = PhoneCapabilities::all();
        let target = PushTarget {
            computer: ComputerId::from_bytes([1; 16]),
            account: [0; 16],
            conversation: None,
            title: "登入表單",
            collapse_tag: "Qm9vazEyMzQ1Njc4OTAx",
            created_at_millis: 1,
            capabilities: &capabilities,
        };
        let mut prefs = NotificationPrefs::new(language);
        prefs.is_detailed = is_detailed;
        PushMessage::build(trigger, &target, &prefs, |message, language| {
            fallback(message, language, "MacBook Pro")
        })
        .unwrap()
        .unwrap()
        .fallback
    }

    fn asks(member: &str) -> PushTrigger<'_> {
        PushTrigger::CrewTask {
            project: "g1a2b3",
            goal: "o1a2b3",
            task: "t4k2az",
            member,
            need: PushCrewNeed::Question,
            question: Some("用 A 還是 B？"),
        }
    }

    #[test]
    fn a_question_names_its_member_in_each_language() {
        for (language, said) in [
            (
                "zh-Hant-TW",
                "前端等你回答：用 A 還是 B？ · 登入表單 · MacBook Pro",
            ),
            (
                "zh-Hans",
                "前端等你回答：用 A 還是 B？ · 登入表單 · MacBook Pro",
            ),
            (
                "ja",
                "前端が回答を待っています：用 A 還是 B？ · 登入表單 · MacBook Pro",
            ),
            (
                "en",
                "前端 has a question: 用 A 還是 B？ · 登入表單 · MacBook Pro",
            ),
        ] {
            assert_eq!(line(asks("前端"), language, true), said);
        }
        assert_eq!(
            line(asks("Codex"), "zh-TW", false),
            "Codex 等你回答 · 登入表單 · MacBook Pro",
            "without detail, not what it asks"
        );
    }

    #[test]
    fn each_need_has_words_in_each_language() {
        for language in ["zh-Hant-TW", "zh-Hans", "ja", "en"] {
            for need in [
                PushCrewNeed::AskFirst,
                PushCrewNeed::Menu,
                PushCrewNeed::Authorize,
                PushCrewNeed::GoalFolder,
                PushCrewNeed::NoLead,
                PushCrewNeed::Landing,
            ] {
                let trigger = PushTrigger::CrewGoal {
                    project: "g1a2b3",
                    goal: "o1a2b3",
                    need,
                };
                assert!(line(trigger, language, true).ends_with(" · 登入表單 · MacBook Pro"));
            }
            for need in [
                PushCrewNeed::SignedOut,
                PushCrewNeed::ProgramMissing,
                PushCrewNeed::VersionNotAllowed,
                PushCrewNeed::NeedsAuthorization,
                PushCrewNeed::CannotStart,
            ] {
                let words = line(PushTrigger::CrewWorker { need }, language, true);
                assert!(words.ends_with(" · 登入表單 · MacBook Pro"), "{words}");
            }
        }
        let reply = PushTrigger::CrewReply {
            project: "g1a2b3",
            goal: "o1a2b3",
            summary: Some("做完了"),
        };
        assert_eq!(
            line(reply, "zh-TW", true),
            "監工回覆了：做完了 · 登入表單 · MacBook Pro"
        );
        assert_eq!(
            line(reply, "en", false),
            "The lead replied · 登入表單 · MacBook Pro"
        );
    }
}
