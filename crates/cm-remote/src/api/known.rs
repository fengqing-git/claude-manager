//! Whose agents a phone's app can name, by the features its session was given. What is asked
//! here is about a provider (its accounts, conversations, members, usage and name); what an app
//! of Codex's time can do besides, such as reading a card's words by code, stays with
//! [`PhoneFeature::Codex`] itself.

use cm_chat_proto::Provider;

use super::computer::PhoneFeature;

/// Claude's are always among them. Antigravity's come only beside Codex's, as the features do, so
/// there are three kinds of phones, each knowing all that the one before it knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct KnownProviders {
    codex: bool,
    antigravity: bool,
}

impl KnownProviders {
    /// Every one this version names.
    pub const ALL: Self = Self {
        codex: true,
        antigravity: true,
    };

    /// Those of the phones that know fewer, each more than the one before it.
    pub const FEWER: [Self; 2] = [
        Self {
            codex: false,
            antigravity: false,
        },
        Self {
            codex: true,
            antigravity: false,
        },
    ];

    pub fn of(features: &[PhoneFeature]) -> Self {
        let codex = features.contains(&PhoneFeature::Codex);
        Self {
            codex,
            antigravity: codex && features.contains(&PhoneFeature::Antigravity),
        }
    }

    /// Of the features by their words, as a phone's record keeps them.
    pub fn of_words(features: &[String]) -> Self {
        let has = |feature: &str| features.iter().any(|word| word == feature);
        let codex = has("codex");
        Self {
            codex,
            antigravity: codex && has("antigravity"),
        }
    }

    pub fn has(self, provider: Provider) -> bool {
        match provider {
            Provider::Claude => true,
            Provider::Codex => self.codex,
            Provider::Antigravity => self.antigravity,
            Provider::Unknown => false,
        }
    }

    /// Whose the phone is told that something of `provider`'s is. One from before there was a
    /// choice reads everything as Claude's; any other is told the word, and reads one it does not
    /// know as somebody's it does not know.
    pub fn told(self, provider: Provider) -> Provider {
        if self.codex {
            provider
        } else {
            Provider::Claude
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EACH: [Provider; 4] = [
        Provider::Claude,
        Provider::Codex,
        Provider::Antigravity,
        Provider::Unknown,
    ];

    #[test]
    fn a_phone_knows_antigravity_only_beside_codex() {
        for (features, has) in [
            (&[][..], [true, false, false, false]),
            (&[PhoneFeature::Codex], [true, true, false, false]),
            (&[PhoneFeature::Antigravity], [true, false, false, false]),
            (
                &[PhoneFeature::Antigravity, PhoneFeature::Codex],
                [true, true, true, false],
            ),
            (PhoneFeature::ALL, [true, true, true, false]),
        ] {
            let known = KnownProviders::of(features);
            assert_eq!(EACH.map(|one| known.has(one)), has, "{features:?}");
            let words: Vec<String> = features
                .iter()
                .map(|feature| serde_json::from_value(serde_json::json!(feature)).unwrap())
                .collect();
            assert_eq!(KnownProviders::of_words(&words), known, "{words:?}");
        }
        assert_eq!(KnownProviders::of(PhoneFeature::ALL), KnownProviders::ALL);
        let codex = KnownProviders::of(&[PhoneFeature::Codex]);
        assert_eq!(KnownProviders::FEWER, [KnownProviders::default(), codex]);
    }

    #[test]
    fn only_a_phone_from_before_there_was_a_choice_hears_claude_for_all() {
        let codex = KnownProviders::of(&[PhoneFeature::Codex]);
        assert_eq!(
            EACH.map(|one| KnownProviders::default().told(one)),
            [Provider::Claude; 4]
        );
        assert_eq!(EACH.map(|one| codex.told(one)), EACH);
        assert_eq!(EACH.map(|one| KnownProviders::ALL.told(one)), EACH);
    }
}
