//! What the model asks the person (`elicitation/create`): a form with a field for each question,
//! and beside it one for words of the person's own. It becomes the card for questions, or several
//! where there are more than one can hold; what else is asked so nobody can answer here, and it is
//! turned down at once, which lets the turn go on.

use std::collections::BTreeSet;

use cm_chat_proto::limits::{
    MAX_OTHER_CHARS, MAX_QUESTIONS, MAX_TOOL_STRING_BYTES, cut_bytes, cut_chars,
};
use cm_chat_proto::{CardAsk, Question, QuestionAnswer, QuestionOption};
use serde_json::{Map, Value, json};

use super::wire::{list, text};
use crate::conversation::memory::value_bytes;

pub(crate) const METHOD: &str = "elicitation/create";
/// The notice of one that was turned down.
pub(crate) const DECLINED: &str = "agy_question_declined";
pub(crate) const DECLINED_WORDS: &str = "模型问了一个问题。这里还不能回答，已经替你跳过。";

/// The tool that asks: its card is all that is shown of it.
pub(crate) const TOOL: &str = "ask_question";
/// Before the number of a question, as the name of its field.
const NUMBERED: &str = "q";
/// Behind that name: the field for the person's own words.
const OWN: &str = "_other";

/// The answer that there is none: the model hears that the person skipped it.
pub(crate) fn declined() -> Value {
    json!({ "action": "decline" })
}

/// To one that still waits as its turn is stopped.
pub(crate) fn cancelled() -> Value {
    json!({ "action": "cancel" })
}

#[derive(Debug, Clone, PartialEq)]
struct Field {
    name: String,
    has_own_words: bool,
    question: Question,
    /// What the form calls the options, in the order of the card's.
    values: Vec<String>,
}

impl Field {
    fn read(name: &str, field: &Value, fields: &Map<String, Value>) -> Option<Self> {
        let is_multi = text(field, "type") == Some("array");
        let options = if is_multi {
            list(field.get("items")?, "anyOf")
        } else {
            list(field, "oneOf")
        };
        let (options, values) = options_of(options);
        if options.is_empty() {
            return None;
        }
        let words = text(field, "title").unwrap_or_default().trim();
        let words = if words.is_empty() { name } else { words };
        Some(Self {
            name: name.to_owned(),
            has_own_words: fields.contains_key(&format!("{name}{OWN}")),
            question: Question {
                text: cut_bytes(words, MAX_TOOL_STRING_BYTES).to_owned(),
                header: None,
                options,
                is_multi,
                is_secret: false,
            },
            values,
        })
    }

    /// `given` as the form takes it; none where it does not fit the question or says nothing. To
    /// one that takes a single answer the person's own words are that, as the card has it too.
    fn content_of(&self, given: &QuestionAnswer) -> Option<Vec<(String, Value)>> {
        let value_of = |label: &String| {
            let mut options = self.question.options.iter();
            let at = options.position(|option| option.label == *label)?;
            self.values.get(at)
        };
        let picked: Vec<&String> = given.labels.iter().map(value_of).collect::<Option<_>>()?;
        let own = given.other.as_deref().unwrap_or_default().trim();
        let is_one_too_many = !self.question.is_multi && picked.len() > 1;
        let has_no_room = !own.is_empty() && !self.has_own_words;
        if is_one_too_many || has_no_room || (picked.is_empty() && own.is_empty()) {
            return None;
        }
        let picked = match picked.as_slice() {
            [] => None,
            several if self.question.is_multi => Some(json!(several)),
            [one, ..] => own.is_empty().then(|| json!(one)),
        };
        let own = (!own.is_empty()).then(|| (format!("{}{OWN}", self.name), json!(own)));
        let picked = picked.map(|picked| (self.name.clone(), picked));
        Some(picked.into_iter().chain(own).collect())
    }
}

/// The options as the card has them, and what the form calls each. One that reads like another
/// before it is left out: the desktop would pick both.
fn options_of(options: &[Value]) -> (Vec<QuestionOption>, Vec<String>) {
    let mut seen = BTreeSet::new();
    let options = options.iter().filter_map(|option| {
        let label = unbroken(text(option, "title")?);
        let label = cut_chars(&label, MAX_OTHER_CHARS).to_owned();
        let value = text(option, "const")?.to_owned();
        let is_new = !label.is_empty() && seen.insert(label.clone());
        let option = QuestionOption {
            label,
            description: None,
        };
        is_new.then_some((option, value))
    });
    options.unzip()
}

/// `text` on one line, none of it left out.
fn unbroken(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What comes after an answer.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Next {
    /// The questions the card before had no room for.
    Card(CardAsk),
    /// What `agy` is answered.
    Answer(Value),
}

/// A form on its way through the person's hands.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Form {
    /// The questions nobody was asked yet, those of the card that waits first.
    fields: Vec<Field>,
    /// What was answered on the cards before.
    content: Map<String, Value>,
}

impl Form {
    /// None for one that has anything else in it than the model's questions with their options,
    /// as a server's own may.
    pub(crate) fn read(params: &Value) -> Option<Self> {
        if text(params, "mode").is_some_and(|mode| mode != "form") {
            return None;
        }
        let fields = params.pointer("/requestedSchema/properties")?.as_object()?;
        let is_own_words = |name: &str| {
            let of = name.strip_suffix(OWN);
            of.is_some_and(|of| fields.contains_key(of))
        };
        let asked = fields.iter().filter(|(name, _)| !is_own_words(name));
        let asked = asked.map(|(name, field)| {
            let number: u32 = name.strip_prefix(NUMBERED)?.parse().ok()?;
            Some((number, Field::read(name, field, fields)?))
        });
        let mut asked: Vec<(u32, Field)> = asked.collect::<Option<_>>()?;
        asked.sort_by_key(|(number, _)| *number);
        let mut asked: Vec<Field> = asked.into_iter().map(|(_, field)| field).collect();
        tell_apart(&mut asked);
        (!asked.is_empty()).then(|| Self {
            fields: asked,
            content: Map::new(),
        })
    }

    fn on_card(&self) -> &[Field] {
        &self.fields[..self.fields.len().min(MAX_QUESTIONS)]
    }

    /// The card that asks what comes next.
    pub(crate) fn ask(&self) -> CardAsk {
        let questions = self.on_card().iter();
        CardAsk::Question {
            questions: questions.map(|field| field.question.clone()).collect(),
            is_in_passing: false,
        }
    }

    /// Takes the answers to the card that waits; none where they do not fit it. Who skips it is
    /// asked nothing more, and what they answered before that counts.
    pub(crate) fn take(&mut self, answers: &[QuestionAnswer], is_skipped: bool) -> Option<Next> {
        let asked = self.on_card();
        if is_skipped {
            if !answers.is_empty() {
                return None;
            }
            self.fields.clear();
        } else {
            if answers.len() != asked.len() {
                return None;
            }
            let given = asked.iter().zip(answers);
            let given = given.map(|(field, given)| field.content_of(given));
            let given: Vec<_> = given.collect::<Option<_>>()?;
            let count = asked.len();
            self.content.extend(given.into_iter().flatten());
            self.fields.drain(..count);
        }
        if !self.fields.is_empty() {
            return Some(Next::Card(self.ask()));
        }
        let content = std::mem::take(&mut self.content);
        Some(Next::Answer(if content.is_empty() {
            declined()
        } else {
            json!({ "action": "accept", "content": content })
        }))
    }

    pub(crate) fn bytes(&self) -> usize {
        let of = |field: &Field| {
            let options = field.question.options.iter().zip(&field.values);
            let options = options.map(|(option, value)| option.label.len() + value.len() + 64);
            field.question.text.len() + options.sum::<usize>() + 64
        };
        let content = self.content.values().map(value_bytes);
        self.fields.iter().map(of).chain(content).sum()
    }
}

/// Numbers a question that says the same as one before it: the desktop knows each by its text.
fn tell_apart(fields: &mut [Field]) {
    let mut seen = BTreeSet::new();
    for field in fields {
        let words = field.question.text.clone();
        let mut count = 2;
        while !seen.insert(field.question.text.clone()) {
            field.question.text = format!("{words} ({count})");
            count += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn one(title: &str, options: &[&str]) -> Value {
        let options = (1..).zip(options);
        let options: Value = options
            .map(|(value, title)| json!({ "const": value.to_string(), "title": title }))
            .collect();
        json!({ "type": "string", "title": title, "oneOf": options })
    }

    fn several(title: &str, options: &[&str]) -> Value {
        let options = one(title, options)["oneOf"].clone();
        json!({ "type": "array", "title": title, "items": { "anyOf": options } })
    }

    fn asking(questions: &[Value]) -> Value {
        let mut fields = Map::new();
        for (number, question) in (1..).zip(questions) {
            fields.insert(format!("q{number}"), question.clone());
            let own = json!({ "type": "string", "title": "Other" });
            fields.insert(format!("q{number}_other"), own);
        }
        let schema = json!({ "type": "object", "properties": fields });
        json!({ "mode": "form", "message": "The agent asks.", "requestedSchema": schema })
    }

    fn form(questions: &[Value]) -> Form {
        Form::read(&asking(questions)).expect("a form of questions")
    }

    fn says(labels: &[&str], other: Option<&str>) -> QuestionAnswer {
        QuestionAnswer {
            labels: labels.iter().map(|label| (*label).to_owned()).collect(),
            other: other.map(str::to_owned),
        }
    }

    fn accepted(content: Value) -> Option<Next> {
        Some(Next::Answer(
            json!({ "action": "accept", "content": content }),
        ))
    }

    fn texts(ask: &CardAsk) -> Vec<&str> {
        let CardAsk::Question { questions, .. } = ask else {
            panic!("{ask:?}");
        };
        questions.iter().map(|one| one.text.as_str()).collect()
    }

    #[test]
    fn the_answers_go_under_the_forms_own_names() {
        let asked = form(&[
            one("Which colour?", &["red", "blue"]),
            several("Which sizes?", &["small", "large"]),
        ]);
        let answers = [
            says(&["blue"], None),
            says(&["large", "small"], Some(" tiny ")),
        ];
        let content = json!({ "q1": "2", "q2": ["2", "1"], "q2_other": "tiny" });
        assert_eq!(asked.clone().take(&answers, false), accepted(content));
        let answers = [says(&["blue"], Some("dark blue")), says(&["small"], None)];
        let content = json!({ "q1_other": "dark blue", "q2": ["1"] });
        assert_eq!(asked.clone().take(&answers, false), accepted(content));
        let answers = [says(&[], Some("green")), says(&[], Some("tiny"))];
        let content = json!({ "q1_other": "green", "q2_other": "tiny" });
        assert_eq!(asked.clone().take(&answers, false), accepted(content));
        assert_eq!(
            asked.clone().take(&[], true),
            Some(Next::Answer(declined()))
        );
    }

    #[test]
    fn an_answer_that_does_not_fit_is_none() {
        let asked = form(&[one("Which colour?", &["red", "blue"])]);
        for answers in [
            vec![],
            vec![says(&[], None)],
            vec![says(&[], Some(" "))],
            vec![says(&["green"], None)],
            vec![says(&["red", "blue"], None)],
            vec![says(&["red"], None), says(&["red"], None)],
        ] {
            let mut form = asked.clone();
            assert_eq!(form.take(&answers, false), None, "{answers:?}");
            assert_eq!(form, asked, "it waits as it did");
        }
        assert_eq!(asked.clone().take(&[says(&["red"], None)], true), None);
        // No room for words of one's own.
        let mut params = asking(&[one("Which colour?", &["red", "blue"])]);
        let fields = &mut params["requestedSchema"]["properties"];
        fields.as_object_mut().expect("fields").remove("q1_other");
        let mut form = Form::read(&params).expect("a form");
        assert_eq!(form.take(&[says(&[], Some("green"))], false), None);
    }

    /// The tenth comes behind the second, and none is left out.
    #[test]
    fn more_than_a_card_holds_come_one_card_after_the_other() {
        let titles: Vec<String> = (1..=10).map(|number| format!("Q{number}?")).collect();
        let questions: Vec<Value> = titles.iter().map(|title| one(title, &["a", "b"])).collect();
        let mut asked = form(&questions);
        assert_eq!(texts(&asked.ask()), titles[..4]);
        let four = vec![says(&["a"], None); 4];
        let Some(Next::Card(next)) = asked.take(&four, false) else {
            panic!("no second card");
        };
        assert_eq!(texts(&next), titles[4..8]);
        let mut skips = asked.clone();
        let content: Map<String, Value> = (1..=4)
            .map(|number| (format!("q{number}"), json!("1")))
            .collect();
        assert_eq!(skips.take(&[], true), accepted(json!(content)));
        let Some(Next::Card(next)) = asked.take(&four, false) else {
            panic!("no third card");
        };
        assert_eq!(texts(&next), titles[8..]);
        let two = vec![says(&["b"], None); 2];
        let Some(Next::Answer(answer)) = asked.take(&two, false) else {
            panic!("no answer");
        };
        assert_eq!(answer["content"].as_object().map(Map::len), Some(10));
        assert_eq!(answer["content"]["q10"], "2");
    }

    #[test]
    fn questions_and_options_that_read_alike_are_told_apart() {
        let asked = form(&[
            one("Which?", &["red", " red", "", "blue\nor so"]),
            one("Which?", &["red", "blue"]),
        ]);
        let ask = asked.ask();
        assert_eq!(texts(&ask), ["Which?", "Which? (2)"]);
        let CardAsk::Question { questions, .. } = ask else {
            unreachable!();
        };
        let labels: Vec<&str> = questions[0]
            .options
            .iter()
            .map(|option| option.label.as_str())
            .collect();
        assert_eq!(labels, ["red", "blue or so"]);
        let answers = [says(&["blue or so"], None), says(&["red"], None)];
        let content = json!({ "q1": "4", "q2": "1" });
        assert_eq!(asked.clone().take(&answers, false), accepted(content));
    }

    #[test]
    fn what_is_no_question_is_no_card() {
        let with = |field: Value| {
            let mut params = asking(&[one("Which?", &["a", "b"])]);
            params["requestedSchema"]["properties"]["more"] = field;
            params
        };
        let mut at_an_address = asking(&[one("Which?", &["a", "b"])]);
        at_an_address["mode"] = json!("url");
        for params in [
            json!(null),
            json!({ "mode": "form" }),
            asking(&[]),
            at_an_address,
            with(one("Which?", &["a", "b"])),
            with(json!({ "type": "string", "title": "Your password" })),
            with(json!({ "type": "boolean" })),
            with(json!({ "type": "array", "items": {} })),
            with(json!({ "type": "string", "oneOf": [] })),
            with(json!(7)),
        ] {
            assert_eq!(Form::read(&params), None, "{params}");
        }
    }
}
