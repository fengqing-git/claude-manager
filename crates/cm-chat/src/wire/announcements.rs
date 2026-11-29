//! The settings' `companyAnnouncements`, which Claude Code shows under its logo
//! (`org/companyAnnouncements.ts`): bounded and made plain text before anything draws them.

use serde_json::Value;

use super::event::BridgeEvent;
use super::values::{Object, cut_units, is_true, js_trim};

const MAX_ANNOUNCEMENTS: usize = 10;
const MAX_ANNOUNCEMENT_UNITS: usize = 10_000;

/// Characters that turn text around (`Bidi_Control`).
fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn plain_text(value: &Value) -> Option<String> {
    let text = value.as_str()?;
    let start = cut_units(text, MAX_ANNOUNCEMENT_UNITS * 2)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let shown: String = start
        .chars()
        .filter(|&c| c == '\n' || c == '\t' || !(c.is_control() || is_bidi_control(c)))
        .collect();
    let cut = cut_units(js_trim(&shown), MAX_ANNOUNCEMENT_UNITS);
    (!cut.is_empty()).then(|| cut.to_owned())
}

/// The plugin's `company_announcements` event; `None` for anything of another shape.
pub(crate) fn parse_company_announcements(raw: &Object) -> Option<BridgeEvent> {
    let mut texts: Vec<String> = Vec::new();
    for entry in raw.get("texts")?.as_array()?.iter().take(MAX_ANNOUNCEMENTS) {
        if let Some(text) = plain_text(entry)
            && !texts.contains(&text)
        {
            texts.push(text);
        }
    }
    Some(BridgeEvent::CompanyAnnouncements {
        texts,
        is_from_organization: is_true(raw.get("isFromOrganization")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keeps_line_breaks_and_drops_what_turns_text_around() {
        let raw = json!({
            "texts": ["  Welcome\r\nto \u{202e}the\u{7} team\t ", "Welcome\nto the team", "", 3],
            "isFromOrganization": true,
        });
        let event = parse_company_announcements(raw.as_object().expect("an object"));
        assert_eq!(
            event,
            Some(BridgeEvent::CompanyAnnouncements {
                texts: vec!["Welcome\nto the team".to_owned()],
                is_from_organization: true,
            })
        );
    }
}
