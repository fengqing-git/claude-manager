//! The language the person reads Claude Manager in: the app's language setting. Claude Manager's
//! own words to Claude stay English; what Claude writes for the person is asked for in this one.

use cm_model::Language;

use super::Crew;

/// The language's name in Claude's English instructions.
pub(crate) fn name(language: Language) -> &'static str {
    match language {
        Language::En => "English",
        Language::ZhTw => "Traditional Chinese (zh-TW)",
        Language::ZhCn => "Simplified Chinese (zh-CN)",
        Language::Ja => "Japanese",
    }
}

impl Crew {
    /// The person's language now; a conversation reads it as its program starts.
    pub(crate) fn persons_language(&self) -> Language {
        (self.language)()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_language_of_the_app_has_a_name_claude_reads() {
        let names: Vec<&str> = [Language::En, Language::ZhTw, Language::ZhCn, Language::Ja]
            .into_iter()
            .map(name)
            .collect();
        assert_eq!(
            names,
            [
                "English",
                "Traditional Chinese (zh-TW)",
                "Simplified Chinese (zh-CN)",
                "Japanese"
            ]
        );
    }

    #[tokio::test]
    async fn the_crew_reads_the_setting_as_it_is_now() {
        let fixture = crate::crew::tests::fixture().await;
        assert_eq!(fixture.crew.persons_language(), Language::En);
    }
}
