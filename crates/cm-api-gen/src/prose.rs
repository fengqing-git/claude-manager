//! The `///` of methods and types, written for people inside the daemon, in the public API's
//! words: its method and type names, and the values of constants instead of their names.

use cm_proto::plugin_api::{Exposed, ExposedEvent};

use crate::names::comparable;
use crate::repository::Repository;
use crate::rust::Constant;

pub struct Prose<'a> {
    pub repository: &'a Repository,
    pub methods: &'a [Exposed],
    pub events: &'a [ExposedEvent],
}

impl Prose<'_> {
    pub fn public(&self, docs: &str) -> String {
        // Every second part stands between backticks.
        let parts: Vec<&str> = docs.split('`').collect();
        let mut public = String::new();
        let mut is_link = false;
        for (index, part) in parts.iter().enumerate() {
            if index % 2 == 1 {
                let after = parts.get(index + 1).copied().unwrap_or_default();
                public.push_str(&self.code(part, after_link(after)));
                continue;
            }
            let text = if is_link { after_link(part) } else { part };
            is_link = text.ends_with('[')
                && parts
                    .get(index + 2)
                    .is_some_and(|after| after.starts_with(']'));
            public.push_str(if is_link {
                &text[..text.len() - 1]
            } else {
                text
            });
        }
        public.trim().to_owned()
    }

    /// What stands between two backticks, with them, and before `after`.
    fn code(&self, code: &str, after: &str) -> String {
        let method = self.methods.iter().find(|entry| entry.method == code);
        let event = self.events.iter().find(|entry| entry.event == code);
        let api = method.and_then(|entry| entry.exposure.api());
        if let Some(api) = api.or_else(|| event.and_then(|entry| entry.exposure.api())) {
            return format!("`{api}`");
        }
        if method.is_some() || event.is_some() {
            return format!("`{code}`");
        }
        if code == "None" {
            return "`null`".to_owned();
        }
        let Repository {
            sources,
            overrides,
            declarations,
            ..
        } = self.repository;
        let mut path = code.rsplit("::");
        let last = path.next().unwrap_or(code);
        match sources.constant(last) {
            Some(Constant::Number(number)) => return measured(number, last, after),
            Some(Constant::Seconds(number)) => return format!("{number} seconds"),
            Some(Constant::Text(text)) => return format!("`{text}`"),
            None => {}
        }
        if declarations.contains_key(last) {
            return format!("`{}`", overrides.type_name(last));
        }
        if let Some(ty) = path.next().and_then(|name| declarations.get(name))
            && let Some(member) = ty
                .ty
                .find_name(&|name| comparable(name) == comparable(last))
        {
            return format!("`{}.{member}`", overrides.type_name(&ty.name));
        }
        // `instance.proxyId`, a field of a field called `instance`.
        match code.split_once('.') {
            Some((word, rest)) => format!("`{}.{rest}`", overrides.word(word)),
            None => format!("`{}`", code.strip_prefix("crate::").unwrap_or(code)),
        }
    }
}

/// A constant's number with the unit its name ends in, unless that word follows anyway.
fn measured(number: u64, constant: &str, after: &str) -> String {
    const KIB: u64 = 1024;
    let unit = match constant.rsplit('_').next() {
        Some("BYTES") => "byte",
        Some("CHARS") => "character",
        Some("SECS" | "SECONDS") => "second",
        _ => return number.to_string(),
    };
    if after.trim_start().starts_with(unit) {
        number.to_string()
    } else if unit == "byte" && number.is_multiple_of(KIB * KIB) {
        format!("{} MiB", number / (KIB * KIB))
    } else if unit == "byte" && number.is_multiple_of(KIB) {
        format!("{} KiB", number / KIB)
    } else {
        format!("{number} {unit}s")
    }
}

/// What follows the `]` of a link, without where the link leads.
fn after_link(text: &str) -> &str {
    let text = text.strip_prefix(']').unwrap_or(text);
    match text
        .strip_prefix('(')
        .and_then(|target| target.split_once(')'))
    {
        Some((_, rest)) => rest,
        None => text,
    }
}

/// The docs' first sentence, on one line.
pub fn first_sentence(docs: &str) -> String {
    let text = docs.split_whitespace().collect::<Vec<_>>().join(" ");
    let end = text.match_indices(". ").find(|(index, _)| {
        let next = text[index + 2..].chars().next();
        next.is_some_and(|c| !c.is_lowercase())
    });
    match end {
        Some((index, _)) => text[..=index].to_owned(),
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_has_the_unit_of_its_constant() {
        for (number, constant, after, text) in [
            (49_152, "MAX_THUMBNAIL_BYTES", ".", "48 KiB"),
            (8_388_608, "MAX_IMAGE_BYTES", " as given", "8 MiB"),
            (1_000, "MAX_LINE_BYTES", ";", "1000 bytes"),
            (524_288, "IMAGE_CHUNK_BYTES", "\nbytes", "524288"),
            (200, "MAX_TITLE_CHARS", ".", "200 characters"),
            (200, "LIST_PAGE", " by default", "200"),
        ] {
            assert_eq!(measured(number, constant, after), text);
        }
    }

    #[test]
    fn a_sentence_ends_before_a_capital() {
        for (docs, sentence) in [
            ("Starts it.", "Starts it."),
            (
                "A port,\nsuch as 80. `force` skips it.",
                "A port, such as 80.",
            ),
            (
                "At most 5 MB, e.g. a photo. Then more.",
                "At most 5 MB, e.g. a photo.",
            ),
            ("", ""),
        ] {
            assert_eq!(first_sentence(docs), sentence);
        }
    }
}
