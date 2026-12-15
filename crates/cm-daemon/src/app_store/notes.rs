//! `store.releaseNotes` (`docs/app-store.md`〈目錄的排序與更新說明〉): what changed in a version,
//! as its publisher wrote it, from the answer that also names the version's package. Only for show:
//! the notes are not in the signed document and may still change, so nothing is checked or
//! installed by them.

use cm_model::Language;
use cm_proto::{ApiError, StoreReleaseNotes, StoreReleaseNotesQuery};
use serde::Deserialize;
use serde_json::Value;

use super::AppStore;
use super::server::{About, invalid, not_understood};
use super::text::is_slug;
use super::wire::release_notes;
use crate::auth::client::Call;
use crate::update::version::Version;

/// The answer of `…/package`: the envelope, at most 2 MiB of JSON, and the notes.
const ANSWER_LIMIT: usize = 3 * 1024 * 1024;

#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    notes: Value,
}

impl AppStore {
    pub(super) async fn release_notes(
        &self,
        query: StoreReleaseNotesQuery,
        language: Language,
    ) -> Result<StoreReleaseNotes, ApiError> {
        let StoreReleaseNotesQuery { slug, version, .. } = query;
        if !is_slug(&slug) {
            return Err(invalid("slug"));
        }
        if Version::parse(&version).is_none() {
            return Err(invalid("version"));
        }
        let call = Call::get(format!(
            "/v1/store/plugins/{slug}/package?version={version}"
        ))
        .limit(ANSWER_LIMIT);
        let bytes = self.ask(call, About::plugin(&slug)).await?;
        Ok(StoreReleaseNotes {
            notes: notes(&bytes, language)?,
            version,
        })
    }
}

/// The notes of a package answer in `language` or the closest one written.
fn notes(answer: &[u8], language: Language) -> Result<Option<String>, ApiError> {
    let answer: Answer = serde_json::from_slice(answer).map_err(not_understood)?;
    Ok(release_notes(&answer.notes, language))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notes_of_a_real_package_answer() {
        let answer = include_bytes!("fixtures/package-proxy-health.json");
        assert_eq!(
            notes(answer, Language::ZhTw).unwrap().as_deref(),
            Some(
                "代理失效時，改用備用代理前會先再試一次，不再因為短暫斷線就切換。\n\
                 檢查結果多了延遲的走勢圖。\n\
                 修正 IPv6 代理被誤判為無法使用。"
            )
        );
        assert_eq!(
            notes(answer, Language::Ja).unwrap().as_deref(),
            Some(
                "Tries a failing proxy once more before switching to a backup, so a brief drop \
                 no longer switches it.\nResults now show a latency trend.\nIPv6 proxies are no \
                 longer reported as unusable."
            )
        );
    }

    #[test]
    fn the_notes_of_a_package_answer_in_the_closest_language() {
        let answer = r#"{
            "document": {"payload": "eyJ2IjoxfQ", "signature": "c2ln", "keyId": "114d07dce38de82d"},
            "url": "https://cmc.moe/v1/store/packages/bc4a.zip",
            "size": 48213,
            "sha256": "bc4a",
            "notes": {"zh-TW": "加上攝氏與華氏的切換。\r\n\r\n修好\u200b顯示", "en": "Switch units."}
        }"#
        .as_bytes();
        assert_eq!(
            notes(answer, Language::ZhCn).unwrap().as_deref(),
            Some("加上攝氏與華氏的切換。\n\n修好顯示")
        );
        assert_eq!(
            notes(answer, Language::Ja).unwrap().as_deref(),
            Some("Switch units.")
        );
    }

    #[test]
    fn a_package_answer_without_notes_has_none() {
        let before = br#"{"document": {}, "url": "", "size": 1, "sha256": ""}"#;
        assert_eq!(notes(before, Language::En).unwrap(), None);
        for odd in [
            r#"{"notes": {}}"#,
            r#"{"notes": null}"#,
            r#"{"notes": "Switch units."}"#,
            r#"{"notes": {"en": 3}}"#,
            r#"{"notes": {"en": "  \n  "}}"#,
        ] {
            assert_eq!(notes(odd.as_bytes(), Language::En).unwrap(), None, "{odd}");
        }
        assert!(notes(b"not json", Language::En).is_err());
    }
}
