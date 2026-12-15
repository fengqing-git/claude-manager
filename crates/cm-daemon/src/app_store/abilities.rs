//! What a plugin may do, as the app tells the person
//! (`docs/app-store.md`〈安裝面板與「這個插件會做的事」〉): made from the scopes and hosts of its
//! signed document, in the app's fixed order and words, with the publisher's reasons.

use std::collections::BTreeMap;

use cm_model::Language;
use cm_proto::{PluginAbilities, PluginAbility};

use super::document::PackageDocument;
use super::sentences::{self, Group, SENTENCES};
use super::text::{label, pick};

/// The longest reason a publisher gives, in characters.
const MAX_WHY_CHARS: usize = 200;

/// The publisher's reasons, by scope and by host, each in the languages they wrote (`zh-TW`,
/// `en`, …): from the manifest of an installed package, or from the store's page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Whys {
    pub(crate) scopes: BTreeMap<String, BTreeMap<String, String>>,
    pub(crate) hosts: BTreeMap<String, BTreeMap<String, String>>,
}

/// What a plugin may do, made from its signed document: the scopes it lists and the hosts it
/// connects to, in the app's fixed order, with the publisher's reasons in `language` or the
/// closest one they wrote.
pub(crate) fn abilities(
    document: &PackageDocument,
    whys: &Whys,
    language: Language,
) -> PluginAbilities {
    let mut abilities = PluginAbilities::default();
    for sentence in &SENTENCES {
        if !document
            .permissions
            .iter()
            .any(|scope| scope == sentence.scope)
        {
            continue;
        }
        let ability = PluginAbility {
            scope: sentence.scope.to_owned(),
            host: None,
            text: sentence.text(language).to_owned(),
            why: why(whys.scopes.get(sentence.scope), language),
        };
        match sentence.group {
            Group::Sees => abilities.sees.push(ability),
            Group::Does => abilities.does.push(ability),
        }
    }
    for (at, host) in document.network.iter().enumerate() {
        if document.network[..at].contains(host) {
            continue;
        }
        abilities.connects.push(PluginAbility {
            scope: "network".to_owned(),
            host: Some(host.clone()),
            text: sentences::connect(host, language),
            why: why(whys.hosts.get(host), language),
        });
    }
    abilities
}

fn why(texts: Option<&BTreeMap<String, String>>, language: Language) -> Option<String> {
    let (_, text) = pick(texts?, language)?;
    label(text, MAX_WHY_CHARS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn whys(pairs: &[(&str, &str, &str)]) -> BTreeMap<String, BTreeMap<String, String>> {
        let mut whys: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        for (key, language, text) in pairs {
            whys.entry((*key).to_owned())
                .or_default()
                .insert((*language).to_owned(), (*text).to_owned());
        }
        whys
    }

    #[test]
    fn says_what_the_signed_document_lists_in_the_apps_order() {
        let mut document = super::super::document::tests::package();
        document.permissions = vec![
            "chat.send".into(),
            "storage".into(),
            "accounts.read".into(),
            "notify".into(),
            "ui".into(),
        ];
        document.network = vec!["api.open-meteo.com".into(), "api.open-meteo.com".into()];
        let whys = Whys {
            scopes: whys(&[
                ("chat.send", "zh-TW", "只在你按下分析時"),
                ("chat.send", "en", "Only when you press Analyze"),
            ]),
            hosts: whys(&[("api.open-meteo.com", "en", "Looks up the weather")]),
        };
        let said = abilities(&document, &whys, Language::ZhCn);
        let scopes = |list: &[PluginAbility]| {
            list.iter()
                .map(|item| item.scope.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(scopes(&said.sees), ["accounts.read"]);
        assert_eq!(scopes(&said.does), ["chat.send", "notify"]);
        assert_eq!(
            said.does[0].text,
            "用你的账号开 Claude 对话并发消息、整理对话；它开的对话只能读你挑的文件夹"
        );
        assert_eq!(said.does[0].why.as_deref(), Some("只在你按下分析時"));
        assert_eq!(said.does[1].why, None);
        assert_eq!(said.connects.len(), 1);
        assert_eq!(said.connects[0].host.as_deref(), Some("api.open-meteo.com"));
        assert_eq!(said.connects[0].text, "连接到：api.open-meteo.com");
        assert_eq!(
            said.connects[0].why.as_deref(),
            Some("Looks up the weather")
        );

        document.permissions = vec!["storage".into(), "ui".into()];
        document.network = Vec::new();
        assert!(abilities(&document, &Whys::default(), Language::En).is_empty());
    }
}
