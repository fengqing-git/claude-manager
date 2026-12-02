//! The plugin's answers to the view's own requests, and what it says of the session's modes.

use serde_json::Value;

use super::event::{BridgeEvent, EffortWord, FillRefusal};
use super::values::{
    MAX_NAME_UNITS, Object, array, boolean, has_control, is_true, name, one_of, plain, request_id,
    text_or_empty,
};

const MAX_STOP_TEXT_UNITS: usize = 300;
const MAX_MODE_TEXT_UNITS: usize = 500;
const MAX_STYLES: usize = 60;
const MAX_STYLE_UNITS: usize = 100;

const FILL_REFUSALS: &[(&str, FillRefusal)] = &[
    ("dialog", FillRefusal::Dialog),
    ("no_composer", FillRefusal::NoComposer),
    ("draft", FillRefusal::Draft),
    ("absent", FillRefusal::Absent),
    ("unknown", FillRefusal::Unknown),
];

const EFFORT_WORDS: &[(&str, EffortWord)] = &[
    ("low", EffortWord::Low),
    ("medium", EffortWord::Medium),
    ("high", EffortWord::High),
    ("xhigh", EffortWord::Xhigh),
    ("max", EffortWord::Max),
    ("auto", EffortWord::Auto),
];

/// A value that JSON `null` leaves out on purpose: `Ok(None)` for null, `Ok(Some)` for one that
/// reads, `Err` for anything else. Absent is `Err` unless `is_absent_null`.
fn nullable<T>(
    value: Option<&Value>,
    is_absent_null: bool,
    read: impl Fn(Option<&Value>) -> Option<T>,
) -> Result<Option<T>, ()> {
    match value {
        Some(Value::Null) => Ok(None),
        None if is_absent_null => Ok(None),
        value => read(value).map(Some).ok_or(()),
    }
}

/// A style's name: 1–100 units, none of them a control character.
fn style_name(value: Option<&Value>) -> Option<String> {
    plain(value, MAX_STYLE_UNITS)
}

fn mode_text(raw: &Object) -> String {
    text_or_empty(raw.get("text"), MAX_MODE_TEXT_UNITS)
}

pub(crate) fn parse_mode_event(raw: &Object) -> Option<BridgeEvent> {
    match raw.get("kind")?.as_str()? {
        "prompt_filled" => Some(BridgeEvent::PromptFilled {
            request_id: request_id(raw.get("requestId"))?,
            is_filled: boolean(raw.get("isFilled"))?,
            refusal: nullable(raw.get("refusal"), false, |value| {
                one_of(value, FILL_REFUSALS)
            })
            .ok()?,
        }),
        "task_stop" => {
            let task = raw
                .get("task")
                .and_then(Value::as_str)
                .filter(|task| {
                    !task.is_empty()
                        && super::values::utf16_len(task) <= MAX_NAME_UNITS
                        && !has_control(task)
                })?
                .to_owned();
            Some(BridgeEvent::TaskStop {
                request_id: request_id(raw.get("requestId"))?,
                task,
                ok: boolean(raw.get("ok"))?,
                text: text_or_empty(raw.get("text"), MAX_STOP_TEXT_UNITS),
            })
        }
        "fast" => Some(BridgeEvent::Fast {
            request_id: nullable(raw.get("requestId"), false, request_id).ok()?,
            is_on: nullable(raw.get("isOn"), true, boolean).ok()?,
            text: mode_text(raw),
            setting: nullable(raw.get("setting"), true, boolean).ok()?,
        }),
        "output_style" => Some(BridgeEvent::OutputStyle {
            request_id: request_id(raw.get("requestId"))?,
            name: style_name(raw.get("name"))?,
            current: nullable(raw.get("current"), true, style_name).ok()?,
            text: mode_text(raw),
        }),
        "effort" => Some(BridgeEvent::Effort {
            request_id: nullable(raw.get("requestId"), false, request_id).ok()?,
            level: nullable(raw.get("level"), false, |value| one_of(value, EFFORT_WORDS)).ok()?,
            text: mode_text(raw),
        }),
        "model" => Some(BridgeEvent::Model {
            request_id: nullable(raw.get("requestId"), false, request_id).ok()?,
            model: nullable(raw.get("model"), false, name).ok()?,
            text: mode_text(raw),
            is_cache_warm: is_true(raw.get("isCacheWarm")),
        }),
        "modes" => {
            let styles = array(raw.get("outputStyles"))?;
            Some(BridgeEvent::Modes {
                fast: nullable(raw.get("fast"), true, boolean).ok()?,
                output_style: nullable(raw.get("outputStyle"), true, style_name).ok()?,
                output_styles: styles
                    .iter()
                    .take(MAX_STYLES)
                    .filter_map(|style| style_name(Some(style)))
                    .collect(),
                is_style_list_complete: is_true(raw.get("isStyleListComplete")),
                is_style_locked: is_true(raw.get("isStyleLocked")),
            })
        }
        _ => None,
    }
}
