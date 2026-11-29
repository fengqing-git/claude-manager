//! Collaboration's results not seen yet, which the Dock badge counts. While the app is out of
//! the Dock (`dock`), the menu bar extra carries them instead: a dot on its icon and a row
//! that opens 「協作」.

use cm_model::Language;

/// The row's words, as the sidebar says them (`common.json` `teamUnseen`).
pub(super) fn text(count: u32, language: Language) -> String {
    match (language, count) {
        (Language::En, 1) => "Collaboration: 1 new result".to_owned(),
        (Language::En, count) => format!("Collaboration: {count} new results"),
        (Language::ZhTw, count) => format!("協作：{count} 個新結果"),
        (Language::ZhCn, count) => format!("协作：{count} 个新结果"),
        (Language::Ja, count) => format!("コラボレーション：新しい結果 {count} 件"),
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
        assert_eq!(text(1, Language::En), "Collaboration: 1 new result");
        assert_eq!(text(4, Language::En), "Collaboration: 4 new results");
        assert_eq!(text(2, Language::ZhTw), "協作：2 個新結果");
        assert_eq!(text(2, Language::ZhCn), "协作：2 个新结果");
        assert_eq!(text(2, Language::Ja), "コラボレーション：新しい結果 2 件");
    }
}
