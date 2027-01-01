//! What `agy models` prints: a line for each model with each of its efforts, its name and what
//! people call it. The efforts of a model are one choice here, as in a conversation with it.

use cm_chat_proto::ModelChoice;
use cm_model::plain_text::plain_line;
use jiff::Timestamp;

use super::seen::KeptModels;

/// The program's own, the lowest first.
const EFFORTS: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];
const MAX_MODELS: usize = 200;
const MAX_NAME: usize = 200;

/// `None` where it lists none.
pub(super) fn read(stdout: &str, now: Timestamp) -> Option<KeptModels> {
    let mut models: Vec<ModelChoice> = Vec::new();
    for (name, label) in stdout.lines().filter_map(|line| line.split_once('\t')) {
        let (name, label) = (name.trim(), label.trim());
        if name.is_empty() || name.contains(char::is_whitespace) || name.len() > MAX_NAME {
            continue;
        }
        let (id, label, effort) = split(name, label);
        let at = match models.iter().position(|model| model.id == id) {
            Some(at) => at,
            None if models.len() == MAX_MODELS => break,
            None => {
                models.push(ModelChoice {
                    id: id.to_owned(),
                    label: plain_line(label, MAX_NAME),
                    ..ModelChoice::default()
                });
                models.len() - 1
            }
        };
        let model = &mut models[at];
        if let Some(effort) = effort {
            let efforts = model.efforts.get_or_insert_default();
            if !efforts.iter().any(|known| known == effort) {
                efforts.push(effort.to_owned());
                efforts.sort_by_key(|effort| EFFORTS.iter().position(|known| known == effort));
            }
        }
    }
    (!models.is_empty()).then_some(KeptModels {
        models,
        default_model: None,
        read_at: Some(now),
    })
}

/// `gemini-4-neon-high` and `Gemini 4 Neon (High)` are the model `gemini-4-neon` with an effort.
fn split<'a>(name: &'a str, label: &'a str) -> (&'a str, &'a str, Option<&'a str>) {
    let whole = (name, label, None);
    let Some((id, effort)) = name.rsplit_once('-') else {
        return whole;
    };
    if !EFFORTS.contains(&effort) {
        return whole;
    }
    let Some((called, shown)) = label
        .strip_suffix(')')
        .and_then(|rest| rest.rsplit_once(" ("))
    else {
        return whole;
    };
    // Only where both say so: a model's own name may end in one of these words.
    if shown.to_lowercase().replace([' ', '-'], "") == effort {
        (id, called, Some(effort))
    } else {
        whole
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_with_its_efforts_is_one_choice() {
        // As 1.6.6 printed them, and in its order.
        let said = "gemini-4-neon-high\tGemini 4 Neon (High)\n\
                    gemini-4-neon-low\tGemini 4 Neon (Low)\n\
                    claude-opus-5-6-xhigh\tClaude Opus 5.6 (Extra High)\n\
                    gpt-oss-max\tGPT-OSS Max\n\
                    \n\
                    A line that is something else\n";
        let read = read(said, Timestamp::UNIX_EPOCH).unwrap();
        let shown: Vec<_> = read
            .models
            .iter()
            .map(|model| {
                let efforts = model.efforts.clone().unwrap_or_default();
                (model.id.as_str(), model.label.as_str(), efforts.join(" "))
            })
            .collect();
        let expected = [
            ("gemini-4-neon", "Gemini 4 Neon", "low high".to_owned()),
            (
                "claude-opus-5-6-xhigh",
                "Claude Opus 5.6 (Extra High)",
                String::new(),
            ),
            ("gpt-oss-max", "GPT-OSS Max", String::new()),
        ];
        assert_eq!(shown, expected);
        assert_eq!(read.read_at, Some(Timestamp::UNIX_EPOCH));
    }

    #[test]
    fn nothing_listed_is_nothing_read() {
        assert_eq!(read("", Timestamp::UNIX_EPOCH), None);
        assert_eq!(
            read("Fetching available models...\n", Timestamp::UNIX_EPOCH),
            None
        );
    }
}
