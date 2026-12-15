//! `overrides.toml`: what a person decided because neither the TypeScript declarations nor the
//! Rust sources settle it.

use std::collections::{BTreeMap, HashMap};

use serde::Deserialize;
use thiserror::Error;

use crate::names::{is_name, kebab};
use crate::ts::Declaration;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Overrides {
    /// Words of names the public API says differently.
    #[serde(default)]
    words: BTreeMap<String, String>,
    /// Public names of whole types, by their TypeScript name.
    #[serde(default)]
    types: BTreeMap<String, String>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum OverrideError {
    #[error("overrides.toml: [types] names {0}, which 'just gen' does not write")]
    NoSuchType(String),
    #[error("overrides.toml: [words] has {0:?}, which is in no name 'just gen' writes")]
    UnusedWord(String),
    #[error("overrides.toml: {0:?} is no WIT name")]
    NotAName(String),
}

impl Overrides {
    /// Refuses entries that no longer match a declaration, so that the file never holds more
    /// than what is still needed.
    pub fn check(&self, declarations: &HashMap<String, Declaration>) -> Result<(), OverrideError> {
        for name in self.words.values().chain(self.types.values()) {
            if !is_name(name) {
                return Err(OverrideError::NotAName(name.clone()));
            }
        }
        for name in self.types.keys() {
            if !declarations.contains_key(name) {
                return Err(OverrideError::NoSuchType(name.clone()));
            }
        }
        for word in self.words.keys() {
            let has_word = |name: &str| kebab(name).split('-').any(|part| part == word);
            let is_used = declarations
                .values()
                .any(|entry| has_word(&entry.name) || entry.ty.find_name(&has_word).is_some());
            if !is_used {
                return Err(OverrideError::UnusedWord(word.clone()));
            }
        }
        Ok(())
    }

    /// A field's, a case's or a type's name as the public API has it.
    pub fn name(&self, name: &str) -> String {
        let kebab = kebab(name);
        let words: Vec<&str> = kebab.split('-').map(|word| self.word(word)).collect();
        words.join("-")
    }

    pub fn word<'a>(&'a self, word: &'a str) -> &'a str {
        self.words.get(word).map_or(word, String::as_str)
    }

    pub fn type_name(&self, name: &str) -> String {
        self.types
            .get(name)
            .cloned()
            .unwrap_or_else(|| self.name(name))
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::ts;

    fn check(overrides: &str) -> Result<(), OverrideError> {
        let declarations = [
            "export type ProxyChange = { proxyId: string, };",
            r#"export type ProxyError = "name_taken" | "unknown";"#,
        ];
        let declarations = declarations.map(|text| {
            let declaration = ts::parse(text).unwrap();
            (declaration.name.clone(), declaration)
        });
        let overrides: Overrides = toml::from_str(overrides).unwrap();
        overrides.check(&HashMap::from(declarations))
    }

    #[test]
    fn takes_entries_that_match_a_type_a_field_or_a_case() {
        let entries = r#"
            [words]
            change = "edit"
            id = "key"
            taken = "used"
            [types]
            ProxyError = "refusal"
        "#;
        assert_eq!(check(entries), Ok(()));
    }

    #[test]
    fn refuses_entries_nothing_matches_any_more() {
        for (entry, error) in [
            (
                r#"types.ProxyFault = "refusal""#,
                OverrideError::NoSuchType("ProxyFault".to_owned()),
            ),
            (
                r#"words.account = "person""#,
                OverrideError::UnusedWord("account".to_owned()),
            ),
            // `proxyId` has the word `id`, not `i`.
            (
                r#"words.i = "me""#,
                OverrideError::UnusedWord("i".to_owned()),
            ),
            (
                r#"types.ProxyError = "Refusal""#,
                OverrideError::NotAName("Refusal".to_owned()),
            ),
        ] {
            assert_eq!(check(entry), Err(error), "{entry}");
        }
    }

    #[test]
    fn refuses_a_kind_of_entry_it_does_not_know() {
        assert!(toml::from_str::<Overrides>(r#"fields.proxyId = "key""#).is_err());
    }
}
