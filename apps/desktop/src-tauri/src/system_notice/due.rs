//! A crew lead's question that nears or passes its due time unanswered (`crew_ask_due`): one
//! notification per question, its later stage in place of the earlier; clicking opens 「協作」.

use std::collections::BTreeMap;

use cm_model::Language;

use super::SystemNote;
use super::text::NEEDS_YOU_PREFIX;

/// The goal's title and the question are cut to fit a banner.
const TITLE_CHARS: usize = 40;
const QUESTION_CHARS: usize = 120;

pub(super) fn ask_due(params: &BTreeMap<String, String>, language: Language) -> SystemNote {
    let said = |key: &str, most: usize| {
        params
            .get(key)
            .map_or_else(String::new, |text| cut(text, most))
    };
    let is_overdue = params.get("stage").is_some_and(|stage| stage == "overdue");
    let title = match (language, is_overdue) {
        (Language::ZhTw, false) => "駕駛員的問題快到期限了",
        (Language::ZhTw, true) => "駕駛員的問題已過期限",
        (Language::ZhCn, false) => "驾驶员的问题快到期限了",
        (Language::ZhCn, true) => "驾驶员的问题已过期限",
        (Language::Ja, false) => "パイロットの質問の期限が近づいています",
        (Language::Ja, true) => "パイロットの質問が期限を過ぎています",
        (Language::En, false) => "A question of the pilot’s is due soon",
        (Language::En, true) => "A question of the pilot’s is overdue",
    };
    let goal = said("title", TITLE_CHARS);
    let question = said("question", QUESTION_CHARS);
    let colon = if language == Language::En {
        ": "
    } else {
        "："
    };
    let body = match (goal.is_empty(), question.is_empty()) {
        (false, false) => format!("{goal}{colon}{question}"),
        (true, _) => question,
        (false, true) => goal,
    };
    SystemNote {
        id: format!("{NEEDS_YOU_PREFIX}due-{}", said("ask", TITLE_CHARS)),
        title: title.to_owned(),
        body,
    }
}

fn cut(text: &str, most: usize) -> String {
    text.chars()
        .filter(|char| !char.is_control())
        .take(most)
        .collect::<String>()
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use cm_proto::{Event, Notice, NoticeCode};

    use super::*;

    fn params(stage: &str) -> BTreeMap<String, String> {
        [
            ("stage", stage),
            ("ask", "k7f2a9"),
            ("title", "登入改版"),
            ("question", "舊的\n資料表可以刪嗎？"),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect()
    }

    #[test]
    fn a_due_question_says_which_goal_asks_what_and_opens_the_crew() {
        let mut notice = Notice::new(NoticeCode::CrewAskDue, None);
        notice.params = params("soon");
        let note = super::super::note_for(&Event::Notice(notice), Language::ZhTw).unwrap();
        assert_eq!(note.id, "needs-you-due-k7f2a9");
        assert_eq!(note.title, "駕駛員的問題快到期限了");
        assert_eq!(note.body, "登入改版：舊的資料表可以刪嗎？");
        let note = ask_due(&params("overdue"), Language::En);
        assert_eq!(note.title, "A question of the pilot’s is overdue");
        assert_eq!(note.body, "登入改版: 舊的資料表可以刪嗎？");
        assert_eq!(
            ask_due(&params("overdue"), Language::Ja).title,
            "パイロットの質問が期限を過ぎています"
        );
        assert_eq!(
            ask_due(&params("soon"), Language::ZhCn).title,
            "驾驶员的问题快到期限了"
        );
        let note = ask_due(&BTreeMap::new(), Language::En);
        assert_eq!(
            (note.id.as_str(), note.body.as_str()),
            ("needs-you-due-", "")
        );
    }
}
