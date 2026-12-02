//! How many tasks need the person in 協作, which the Dock badge counts. While the app is out of
//! the Dock (`dock`), the menu bar extra carries them instead: a dot on its icon and a row that
//! opens 「協作」.

use cm_model::Language;

/// The row's words, as the sidebar says them (`crew.json` `sidebar.needsYou`).
pub(super) fn text(count: u32, language: Language) -> String {
    match (language, count) {
        (Language::En, 1) => "Collaboration: 1 task needs you".to_owned(),
        (Language::En, count) => format!("Collaboration: {count} tasks need you"),
        (Language::ZhTw, count) => format!("協作：{count} 個任務等你"),
        (Language::ZhCn, count) => format!("协作：{count} 个任务等你"),
        (Language::Ja, count) => format!("コラボレーション：あなた待ち {count} 件"),
    }
}

/// The count the extra shows: only while the Dock has no icon to badge, and only when there is
/// something to see.
pub(super) fn shown(count: u32, is_dock_hidden: bool) -> Option<u32> {
    (is_dock_hidden && count > 0).then_some(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_extra_counts_only_while_the_dock_has_no_icon() {
        assert_eq!(shown(3, true), Some(3));
        assert_eq!(shown(3, false), None, "the Dock badge says it");
        assert_eq!(shown(0, true), None);
    }

    #[test]
    fn says_the_count_in_each_language() {
        assert_eq!(text(1, Language::En), "Collaboration: 1 task needs you");
        assert_eq!(text(4, Language::En), "Collaboration: 4 tasks need you");
        assert_eq!(text(2, Language::ZhTw), "協作：2 個任務等你");
        assert_eq!(text(2, Language::ZhCn), "协作：2 个任务等你");
        assert_eq!(text(2, Language::Ja), "コラボレーション：あなた待ち 2 件");
    }
}
