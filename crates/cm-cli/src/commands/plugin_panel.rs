//! The install panel as text: the plugin, who made it, its version, and what it will do. What
//! it will do comes from its signed package; its name and the reasons come from the store.

use cm_proto::{PluginAbilities, PluginPreview, PublisherTier};

use super::plugins::{full_version, plain};
use crate::i18n::Texts;
use crate::output::{BOLD, DIM};

/// What the app's install panel shows, ending with a line break.
pub(super) fn panel(texts: Texts, preview: &PluginPreview) -> String {
    let publisher = plain(&preview.publisher);
    let tier = tier_name(texts, preview.tier);
    let version = full_version(&preview.version, preview.build);
    let mut text = format!("{BOLD}{}{BOLD:#}\n", plain(&preview.name));
    text.push_str(&texts.format(
        "plugins.publisher",
        &[("publisher", &publisher), ("tier", &tier)],
    ));
    text.push('\n');
    text.push_str(&texts.format("plugins.version", &[("version", &version)]));
    text.push_str("\n\n");
    text.push_str(&ability_lines(texts, &preview.abilities));
    text
}

fn tier_name(texts: Texts, tier: PublisherTier) -> &'static str {
    texts.get(match tier {
        PublisherTier::Regular => "plugins.tier.regular",
        PublisherTier::Partner => "plugins.tier.partner",
        PublisherTier::Official => "plugins.tier.official",
    })
}

/// What the plugin will see, do and connect to, each with the publisher's reason when they
/// gave one.
fn ability_lines(texts: Texts, abilities: &PluginAbilities) -> String {
    if abilities.is_empty() {
        return format!("{}\n", texts.get("plugins.abilities.none"));
    }
    let mut text = format!("{}\n", texts.get("plugins.abilities"));
    let groups = [
        ("plugins.abilities.sees", &abilities.sees),
        ("plugins.abilities.does", &abilities.does),
        ("plugins.abilities.connects", &abilities.connects),
    ];
    for (key, items) in groups {
        if items.is_empty() {
            continue;
        }
        text.push_str(&format!("  {}\n", texts.get(key)));
        for item in items {
            text.push_str(&format!("    • {}\n", plain(&item.text)));
            let reason = item.why.as_deref().map(plain).unwrap_or_default();
            let reason = reason.trim_start();
            if !reason.is_empty() {
                let why = texts.format("plugins.abilities.why", &[("why", &reason)]);
                text.push_str(&format!("      {DIM}{why}{DIM:#}\n"));
            }
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use cm_model::Language;
    use cm_proto::{PluginAbility, PluginKind, PluginSupport};

    use super::*;

    fn ability(text: &str, why: Option<&str>) -> PluginAbility {
        PluginAbility {
            scope: "chat.send".to_owned(),
            host: None,
            text: text.to_owned(),
            why: why.map(str::to_owned),
        }
    }

    fn preview(abilities: PluginAbilities) -> PluginPreview {
        PluginPreview {
            id: "id-weather-helper".to_owned(),
            slug: "weather-helper".to_owned(),
            language: Language::En,
            name: "Weather\u{1b}[8m Helper".to_owned(),
            icon: None,
            publisher: "Acme\u{7}".to_owned(),
            tier: PublisherTier::Official,
            version: "1.2.0".to_owned(),
            build: 12,
            kind: PluginKind::App,
            native: false,
            min_app: "1.0.0".to_owned(),
            support: PluginSupport::Supported,
            size: 2048,
            abilities,
            blocked: None,
            package: "ab".to_owned(),
        }
    }

    fn shown(text: &str) -> String {
        anstream::adapter::strip_str(text).to_string()
    }

    #[test]
    fn the_panel_shows_who_made_the_plugin_and_what_it_will_do() {
        let abilities = PluginAbilities {
            sees: vec![ability("Read your accounts", None)],
            does: vec![ability(
                "Send\u{1b}[2K messages",
                Some("To post the forecast\n"),
            )],
            connects: vec![ability("Connect to api.example.com", Some("  "))],
        };
        for &language in Language::ALL {
            let texts = Texts::new(language);
            let text = shown(&panel(texts, &preview(abilities.clone())));
            assert!(text.starts_with("Weather[8m Helper\n"), "{text}");
            let tier = texts.get("plugins.tier.official");
            let publisher = texts.format(
                "plugins.publisher",
                &[("publisher", &"Acme"), ("tier", &tier)],
            );
            assert!(text.contains(&format!("{publisher}\n")), "{text}");
            let version = texts.format("plugins.version", &[("version", &"1.2.0 (12)")]);
            assert!(text.contains(&version), "{text}");
            for key in [
                "plugins.abilities",
                "plugins.abilities.sees",
                "plugins.abilities.does",
                "plugins.abilities.connects",
            ] {
                assert!(text.contains(texts.get(key)), "{key}: {text}");
            }
            assert!(text.contains("    • Send[2K messages\n"), "{text}");
            let why = texts.format("plugins.abilities.why", &[("why", &"To post the forecast")]);
            assert!(text.contains(&format!("      {why}\n")), "{text}");
            // A blank reason says nothing, so it is left out.
            let label = texts.format("plugins.abilities.why", &[("why", &"")]);
            assert_eq!(text.matches(label.as_str()).count(), 1, "{text}");
            assert!(
                !text.contains(texts.get("plugins.abilities.none")),
                "{text}"
            );
        }
    }

    #[test]
    fn a_plugin_that_asks_for_nothing_says_so() {
        for &language in Language::ALL {
            let texts = Texts::new(language);
            let text = shown(&panel(texts, &preview(PluginAbilities::default())));
            let none = format!("\n\n{}\n", texts.get("plugins.abilities.none"));
            assert!(text.ends_with(&none), "{text}");
            assert!(!text.contains(texts.get("plugins.abilities")), "{text}");
        }
    }
}
