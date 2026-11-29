//! The one line a notification shows on a phone that cannot word its kind itself, in the
//! phone's language (Traditional or Simplified Chinese, Japanese, otherwise English): what is
//! asked, with its detail when the phone wants detail, then the conversation, the account and
//! the computer.

use cm_remote::{PushMessage, PushMessageDetail, PushMessageKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Language {
    TraditionalChinese,
    SimplifiedChinese,
    Japanese,
    English,
}

impl Language {
    pub(crate) fn of(tag: &str) -> Self {
        let tag = tag.to_ascii_lowercase();
        let mut parts = tag.split(['-', '_']);
        match parts.next() {
            Some("zh") => {
                let rest: Vec<&str> = parts.collect();
                let is_traditional = rest
                    .iter()
                    .any(|part| matches!(*part, "hant" | "tw" | "hk" | "mo"));
                if is_traditional {
                    Self::TraditionalChinese
                } else {
                    Self::SimplifiedChinese
                }
            }
            Some("ja") => Self::Japanese,
            _ => Self::English,
        }
    }

    /// What the notification is about, and the separator before its detail.
    fn phrase(self, kind: PushMessageKind) -> (&'static str, &'static str) {
        use Language::{English, Japanese, SimplifiedChinese, TraditionalChinese};
        use PushMessageKind::{Approval, Failed, Finished, PlanReview, Question};
        match (self, kind) {
            (TraditionalChinese, Approval) => ("等你核准", "："),
            (TraditionalChinese, Question) => ("Claude 有問題問你", "："),
            (TraditionalChinese, PlanReview) => ("計畫等你審閱", "："),
            (TraditionalChinese, Finished) => ("完成了", "："),
            (TraditionalChinese, Failed) => ("出錯了", "："),
            (TraditionalChinese, _) => ("Claude 需要你", "："),
            (SimplifiedChinese, Approval) => ("等你批准", "："),
            (SimplifiedChinese, Question) => ("Claude 有问题问你", "："),
            (SimplifiedChinese, PlanReview) => ("计划等你审阅", "："),
            (SimplifiedChinese, Finished) => ("完成了", "："),
            (SimplifiedChinese, Failed) => ("出错了", "："),
            (SimplifiedChinese, _) => ("Claude 需要你", "："),
            (Japanese, Approval) => ("承認待ち", "："),
            (Japanese, Question) => ("Claude から質問があります", "："),
            (Japanese, PlanReview) => ("プランの確認待ち", "："),
            (Japanese, Finished) => ("完了しました", "："),
            (Japanese, Failed) => ("エラーが発生しました", "："),
            (Japanese, _) => ("Claude が待っています", "："),
            (English, Approval) => ("Approve", ": "),
            (English, Question) => ("Claude has a question", ": "),
            (English, PlanReview) => ("Review the plan", ": "),
            (English, Finished) => ("Done", ": "),
            (English, Failed) => ("Failed", ": "),
            (English, _) => ("Claude needs you", ": "),
        }
    }

    /// What a card that waited too long and moved to the computer's terminal comes to: where it
    /// went, and where to answer it. The chat view and the list say the same.
    fn moved(self) -> &'static str {
        match self {
            Language::TraditionalChinese => "已轉到電腦的終端機，請到電腦上回答",
            Language::SimplifiedChinese => "已转到电脑的终端，请到电脑上回答",
            Language::Japanese => {
                "コンピュータのターミナルに移りました。コンピュータで回答してください"
            }
            Language::English => "Moved to the computer’s terminal: answer it at the computer",
        }
    }
}

/// The line for `message` in `language`; `account` and `computer` are names to show. `is_moved`:
/// a card nobody answered in time moved to the computer's terminal, which waits for it now.
pub(crate) fn fallback(
    message: &PushMessage,
    language: &str,
    account: &str,
    computer: &str,
    is_moved: bool,
) -> String {
    let language = Language::of(language);
    let (phrase, separator) = if is_moved && message.kind == PushMessageKind::NeedsYou {
        (language.moved(), "")
    } else {
        language.phrase(message.kind)
    };
    let detail = message.detail.as_ref().and_then(|detail| match detail {
        PushMessageDetail::Command { command, .. } => Some(command.text.as_str()),
        PushMessageDetail::Question { first, .. } => Some(first.text.as_str()),
        PushMessageDetail::Error { reason } => Some(reason.text.as_str()),
        PushMessageDetail::Line { text } => Some(text.text.as_str()),
        _ => None,
    });
    let head = match detail.filter(|detail| !detail.is_empty()) {
        Some(detail) => format!("{phrase}{separator}{detail}"),
        None => phrase.to_owned(),
    };
    [
        head.as_str(),
        message.title.text.as_str(),
        account,
        computer,
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_phones_language() {
        assert_eq!(Language::of("zh-Hant-TW"), Language::TraditionalChinese);
        assert_eq!(Language::of("zh-TW"), Language::TraditionalChinese);
        assert_eq!(Language::of("zh-HK"), Language::TraditionalChinese);
        assert_eq!(Language::of("zh-Hans-CN"), Language::SimplifiedChinese);
        assert_eq!(Language::of("zh"), Language::SimplifiedChinese);
        assert_eq!(Language::of("ja-JP"), Language::Japanese);
        assert_eq!(Language::of("en-GB"), Language::English);
        assert_eq!(Language::of("fr"), Language::English);
        for language in [
            Language::TraditionalChinese,
            Language::SimplifiedChinese,
            Language::Japanese,
            Language::English,
        ] {
            assert!(!language.phrase(PushMessageKind::NeedsYou).0.is_empty());
            assert!(!language.moved().is_empty());
        }
    }

    /// The line of a card that moved to the terminal says so, in each language, and goes on
    /// with the conversation, the account and the computer as any other.
    #[test]
    fn a_card_that_moved_to_the_terminal_says_where_to_answer() {
        use cm_remote::api::{NotificationPrefs, PhoneCapabilities};
        use cm_remote::{ComputerId, PushTarget, PushTrigger};

        let capabilities = PhoneCapabilities::all();
        let target = PushTarget {
            computer: ComputerId::from_bytes([1; 16]),
            account: [2; 16],
            conversation: Some([3; 16]),
            title: "Fix auth",
            collapse_tag: "Qm9vazEyMzQ1Njc4OTAx",
            created_at_millis: 1_795_000_000_000,
            capabilities: &capabilities,
        };
        let line = |language: &str, is_moved: bool| {
            let prefs = NotificationPrefs::new(language);
            PushMessage::build(
                PushTrigger::NeedsYou,
                &target,
                &prefs,
                |message, language| fallback(message, language, "Work", "MacBook Pro", is_moved),
            )
            .unwrap()
            .unwrap()
            .fallback
        };
        assert_eq!(
            line("zh-Hant-TW", true),
            "已轉到電腦的終端機，請到電腦上回答 · Fix auth · Work · MacBook Pro"
        );
        assert_eq!(
            line("zh-Hans", true),
            "已转到电脑的终端，请到电脑上回答 · Fix auth · Work · MacBook Pro"
        );
        assert_eq!(
            line("ja", true),
            "コンピュータのターミナルに移りました。コンピュータで回答してください · Fix auth · Work · MacBook Pro"
        );
        assert_eq!(
            line("en", true),
            "Moved to the computer’s terminal: answer it at the computer · Fix auth · Work · MacBook Pro"
        );
        assert_eq!(
            line("en", false),
            "Claude needs you · Fix auth · Work · MacBook Pro"
        );
    }
}
