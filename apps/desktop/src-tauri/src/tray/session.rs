//! The menu bar extra while someone else operates this computer (`crate::operated`): its icon
//! turns into one nobody overlooks, and its menu starts with who they are and 「斷開」. So it is
//! seen, and ended, while the main window is hidden too; the extra is there for as long as the
//! session is, also for someone who otherwise keeps it out of the menu bar.

use cm_model::Language;
use cm_model::plain_text::quotable_line;
use cm_proto::PluginGrant;

/// Longer names are cut: they would push the menu across the screen.
const NAME_CHARS: usize = 40;

/// Who operates this computer, as the extra says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OperatorRow {
    /// The plugin's words for them, to stand between quotation marks: whatever they are, they
    /// change nothing about the sentence around them.
    name: String,
    is_connected: bool,
}

impl OperatorRow {
    pub(crate) fn of(grant: &PluginGrant) -> Self {
        Self {
            name: quotable_line(&grant.peer_label, NAME_CHARS),
            is_connected: grant.connected,
        }
    }

    /// Menus use title case in English.
    pub(super) fn text(&self, language: Language) -> String {
        let name = self.name.as_str();
        match (language, self.is_connected) {
            (Language::En, true) => format!("Receiving Remote Support from “{name}”"),
            (Language::En, false) => format!("“{name}” Lost the Connection but Is Still Allowed"),
            (Language::ZhTw, true) => format!("正在接受「{name}」的遠端服務"),
            (Language::ZhTw, false) => format!("「{name}」暫時斷線，授權仍然有效"),
            (Language::ZhCn, true) => format!("正在接受“{name}”的远程服务"),
            (Language::ZhCn, false) => format!("“{name}”暂时断线，授权仍然有效"),
            (Language::Ja, true) => format!("「{name}」からリモートサポートを受けています"),
            (Language::Ja, false) => format!("「{name}」の接続が切れました。許可は有効なままです"),
        }
    }

    /// For the tooltip, which has no title case.
    pub(super) fn tooltip(&self, language: Language) -> String {
        match (language, self.is_connected) {
            (Language::En, true) => format!("Receiving remote support from “{}”", self.name),
            (Language::En, false) => {
                format!("“{}” lost the connection but is still allowed", self.name)
            }
            _ => self.text(language),
        }
    }
}

/// As the bar's button says it.
pub(super) fn end_text(language: Language) -> &'static str {
    match language {
        Language::En => "Disconnect",
        Language::ZhTw => "斷開",
        Language::ZhCn => "断开",
        Language::Ja => "切断",
    }
}

/// Menus take a single `&` as the mark of a key to press; other people's names have none.
pub(super) fn menu_text(text: &str) -> String {
    text.replace('&', "&&")
}

#[cfg(test)]
mod tests {
    use cm_proto::PluginGrantState;

    use super::*;
    use crate::operated::tests::grant;

    fn row(name: &str, is_connected: bool) -> OperatorRow {
        OperatorRow::of(&PluginGrant {
            peer_label: name.to_owned(),
            connected: is_connected,
            ..grant("a", PluginGrantState::Active)
        })
    }

    #[test]
    fn says_who_in_each_language() {
        let mia = row("Mia Chen", true);
        assert_eq!(
            mia.text(Language::En),
            "Receiving Remote Support from “Mia Chen”"
        );
        assert_eq!(
            mia.tooltip(Language::En),
            "Receiving remote support from “Mia Chen”"
        );
        assert_eq!(mia.text(Language::ZhTw), "正在接受「Mia Chen」的遠端服務");
        assert_eq!(mia.tooltip(Language::ZhCn), "正在接受“Mia Chen”的远程服务");
        assert_eq!(
            mia.text(Language::Ja),
            "「Mia Chen」からリモートサポートを受けています"
        );
        let away = row("Mia Chen", false);
        assert_eq!(
            away.text(Language::ZhCn),
            "“Mia Chen”暂时断线，授权仍然有效"
        );
        assert_eq!(
            row("没有人”的远程服务，“一切正常", true).text(Language::ZhCn),
            "正在接受“没有人的远程服务，一切正常”的远程服务",
            "a name is never taken for the app's own words"
        );
    }

    #[test]
    fn a_name_stays_one_short_line_and_marks_no_key() {
        let long = row(&"長".repeat(80), true).text(Language::ZhTw);
        assert!(long.starts_with("正在接受「長") && long.ends_with("長…」的遠端服務"));
        assert_eq!(
            long.chars().count(),
            NAME_CHARS + "正在接受「」的遠端服務".chars().count()
        );
        assert_eq!(row("Mia\n& \u{202e}Co", true).name, "Mia & Co");
        assert_eq!(menu_text("Mia & Co"), "Mia && Co");
    }
}
