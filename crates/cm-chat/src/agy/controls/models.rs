//! What the account's `agy` offers, as it tells it with every conversation it opens: its models,
//! and the efforts of each, which stand only in the names of a second list
//! (`gemini-4-neon-high`).

use cm_chat_proto::ModelChoice;
use serde_json::Value;

use crate::agy::wire::{list, text};

/// `agy`'s own, the lowest first.
const EFFORTS: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];

/// The models on offer. While nobody told any, whatever is asked for may be.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Offered(Vec<ModelChoice>);

impl Offered {
    pub(super) fn new(models: Vec<ModelChoice>) -> Self {
        Self(models)
    }

    /// By an answer that opened a conversation; none where it lists no model.
    pub(super) fn read(opened: &Value) -> Option<Self> {
        let named = opened.pointer("/models/availableModels");
        let named: Vec<&str> = named
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|row| text(row, "modelId"))
            .collect();
        let option = option_of(opened, "model")?;
        let rows = list(option, "options").iter().filter_map(|row| {
            let id = text(row, "value").filter(|id| !id.is_empty())?;
            let levels = efforts_in(&named, id);
            Some(ModelChoice {
                id: id.to_owned(),
                label: text(row, "name").unwrap_or(id).to_owned(),
                description: text(row, "description").map(str::to_owned),
                efforts: (!levels.is_empty()).then_some(levels),
                ..ModelChoice::default()
            })
        });
        let rows: Vec<ModelChoice> = rows.collect();
        (!rows.is_empty()).then_some(Self(rows))
    }

    /// The efforts of the model the conversation runs on, as its own option has them: that is
    /// the better word on them.
    pub(super) fn note_efforts(&mut self, model: &str, options: &Value) {
        let Some(option) = option_of(options, "thought_level") else {
            return;
        };
        let levels = list(option, "options").iter();
        let levels: Vec<String> = levels
            .filter_map(|row| text(row, "value").map(str::to_owned))
            .collect();
        if let Some(row) = self.0.iter_mut().find(|row| row.id == model) {
            row.efforts = Some(levels);
        }
    }

    pub(super) fn models(&self) -> &[ModelChoice] {
        &self.0
    }

    /// Whether the list has the model, as far as there is one.
    pub(super) fn may_have(&self, name: &str) -> bool {
        self.0.is_empty() || self.row(name).is_some()
    }

    pub(super) fn row(&self, name: &str) -> Option<&ModelChoice> {
        self.0.iter().find(|row| row.id == name)
    }

    /// The efforts the model takes; none where nobody told.
    pub(super) fn efforts(&self, name: &str) -> Option<&[String]> {
        self.row(name)?.efforts.as_deref()
    }

    /// Whether the model takes `level`, as far as anybody told.
    pub(super) fn takes(&self, name: &str, level: &str) -> bool {
        self.efforts(name)
            .is_none_or(|efforts| efforts.iter().any(|known| known == level))
    }

    /// `level` where the model takes it, else the nearest it does, the lower of two; none where
    /// there is no telling which is near.
    pub(super) fn nearest(&self, name: &str, level: &str) -> Option<String> {
        if self.takes(name, level) {
            return Some(level.to_owned());
        }
        let wanted = rank(level)?;
        self.efforts(name)?
            .iter()
            .filter_map(|known| Some((rank(known)?, known)))
            .min_by_key(|(at, _)| (at.abs_diff(wanted), *at))
            .map(|(_, known)| known.clone())
    }
}

/// One of `configOptions`, by its id.
fn option_of<'a>(options: &'a Value, id: &str) -> Option<&'a Value> {
    let options = list(options, "configOptions").iter();
    options.into_iter().find(|one| text(one, "id") == Some(id))
}

/// What the conversation has for the option `id` now.
pub(super) fn current<'a>(options: &'a Value, id: &str) -> Option<&'a str> {
    text(option_of(options, id)?, "currentValue").filter(|value| !value.is_empty())
}

fn rank(level: &str) -> Option<usize> {
    EFFORTS.iter().position(|known| *known == level)
}

/// The efforts with which `model` is in the list.
fn efforts_in(named: &[&str], model: &str) -> Vec<String> {
    let mut levels: Vec<&str> = named
        .iter()
        .filter_map(|name| name.strip_prefix(model)?.strip_prefix('-'))
        .filter(|level| rank(level).is_some())
        .collect();
    levels.sort_by_key(|level| rank(level));
    levels.dedup();
    levels.into_iter().map(str::to_owned).collect()
}
