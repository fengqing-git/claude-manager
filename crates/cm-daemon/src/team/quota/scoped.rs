//! Claude Code's weekly windows of one model or family (`seven_day_opus`, `/usage`'s
//! `weekly_scoped` rows such as "Sonnet only"): listed on their own after the 5-hour and weekly
//! ones. Only the windows of every model hold an account back.

use cm_proto::TeamQuotaWindow;
use jiff::Timestamp;

use super::book::{Reading, Standing, judge};

/// The families Claude Code names its per-model weekly windows after (`rate_limitType`
/// `seven_day_opus`, `seven_day_sonnet`); a `seven_day_` window of anything else
/// (`seven_day_oauth_apps`) counts for every model.
const MODEL_FAMILIES: [&str; 4] = ["opus", "sonnet", "haiku", "fable"];
const MAX_NAME_CHARS: usize = 24;

/// The kind a `/usage` report's `weekly_scoped` row is kept under: the one Claude Code's own
/// events name the same window by (`Sonnet only` → `seven_day_sonnet`), so that both keep one
/// reading.
pub(in crate::team) fn kind_of_scope(display_name: &str) -> String {
    let family: String = display_name
        .split(|character: char| !character.is_ascii_alphanumeric())
        .find(|word| !word.is_empty())
        .unwrap_or("scoped")
        .to_ascii_lowercase()
        .chars()
        .take(MAX_NAME_CHARS)
        .collect();
    format!("seven_day_{family}")
}

/// The model or family a window kind is limited to (`seven_day_opus` → `Opus`), named as a
/// report said it (`said`) when it did; `None` for a window of every model.
pub(in crate::team) fn scope_of(kind: &str, said: Option<&str>) -> Option<String> {
    let rest = kind.strip_prefix("seven_day_")?;
    let family = rest.split('_').next()?;
    if let Some(said) = said.map(str::trim).filter(|said| !said.is_empty()) {
        return Some(said.chars().take(MAX_NAME_CHARS).collect());
    }
    MODEL_FAMILIES.contains(&family).then(|| {
        let mut characters = family.chars();
        characters.next().map_or_else(String::new, |first| {
            first.to_uppercase().chain(characters).collect()
        })
    })
}

/// A cleaned display name a report gave, or `None`.
pub(in crate::team) fn clean_name(name: &str) -> Option<String> {
    let name: String = name
        .chars()
        .filter(|character| !character.is_control())
        .take(MAX_NAME_CHARS)
        .collect();
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

impl Standing {
    /// Adds the window of the model `name`: listed after the others, and holding nothing back.
    pub(in crate::team) fn add_scoped(&mut self, name: String, reading: &Reading, now: Timestamp) {
        let alone = judge(std::iter::once((TeamQuotaWindow::Weekly, reading)), now);
        let Some(mut listed) = alone.windows.into_iter().next() else {
            return;
        };
        listed.name = Some(name);
        self.windows.push(listed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_s_weekly_window_has_one_kind_and_its_name() {
        assert_eq!(kind_of_scope("Sonnet only"), "seven_day_sonnet");
        assert_eq!(kind_of_scope("Opus"), "seven_day_opus");
        assert_eq!(kind_of_scope("Fable 2.0"), "seven_day_fable");
        assert_eq!(kind_of_scope("模型"), "seven_day_scoped");
        assert_eq!(scope_of("seven_day_opus", None).as_deref(), Some("Opus"));
        assert_eq!(
            scope_of("seven_day_sonnet", Some("Sonnet only")).as_deref(),
            Some("Sonnet only")
        );
        assert_eq!(
            scope_of("seven_day_sonnet_only", None).as_deref(),
            Some("Sonnet"),
            "kept under the older kind"
        );
        assert_eq!(scope_of("seven_day", None), None);
        assert_eq!(
            scope_of("seven_day_oauth_apps", None),
            None,
            "every model's"
        );
        assert_eq!(scope_of("five_hour", Some("Opus")), None);
        assert_eq!(clean_name(" Opus\u{7} "), Some("Opus".to_owned()));
        assert_eq!(clean_name("  "), None);
    }
}
