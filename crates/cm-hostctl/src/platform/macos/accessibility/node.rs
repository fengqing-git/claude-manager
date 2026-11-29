//! What the tools see of one element, read in as few round trips as possible.

use objc2_core_foundation::{CFArray, CFRetained, CFString, CFType};

use super::super::super::{Rect, UiQuery};
use super::super::cf_values;
use super::element::{self, AxFailure, Element};

/// Longest value reported for one element; a text view's whole document is not useful in
/// a tree and would crowd out everything else.
const MAX_VALUE_CHARS: usize = 2000;
const MAX_TEXT_CHARS: usize = 500;

/// Attributes read for every node, in this order (see [`NodeReader::read`]).
const ATTRIBUTES: [&str; 9] = [
    "AXRole",
    "AXTitle",
    "AXValue",
    "AXDescription",
    "AXPosition",
    "AXSize",
    "AXEnabled",
    "AXFocused",
    "AXSelected",
];

#[derive(Debug, Clone, PartialEq)]
pub(super) struct NodeInfo {
    pub(super) role: String,
    pub(super) name: Option<String>,
    pub(super) value: Option<String>,
    pub(super) description: Option<String>,
    pub(super) bounds: Option<Rect>,
    pub(super) is_enabled: bool,
    pub(super) is_focused: bool,
    pub(super) is_selected: bool,
    pub(super) actions: Vec<String>,
}

pub(super) struct NodeReader {
    attributes: CFRetained<CFArray<CFString>>,
}

impl NodeReader {
    pub(super) fn new() -> Self {
        let names: Vec<CFRetained<CFString>> = ATTRIBUTES
            .iter()
            .map(|name| CFString::from_static_str(name))
            .collect();
        Self {
            attributes: CFArray::from_retained_objects(&names),
        }
    }

    /// Reads one element. Actions cost another round trip, so searches skip them until a
    /// node matches.
    pub(super) fn read(
        &self,
        element: &Element,
        include_actions: bool,
    ) -> Result<NodeInfo, AxFailure> {
        let values = element.attributes(&self.attributes)?;
        let value = |index: usize| values.get(index).and_then(Option::as_deref);
        let text = |index: usize| {
            value(index)
                .and_then(cf_values::string)
                .filter(|text| !text.is_empty())
                .map(|text| cf_values::truncate(text, MAX_TEXT_CHARS))
        };
        let flag = |index: usize| value(index).and_then(cf_values::boolean);
        let Some(role) = text(0) else {
            // Every live element has a role; none means it went away between requests.
            return Err(AxFailure::Gone);
        };
        let bounds = match (
            value(4).and_then(element::point),
            value(5).and_then(element::size),
        ) {
            (Some(origin), Some(size)) => Some(Rect {
                x: origin.x,
                y: origin.y,
                width: size.width,
                height: size.height,
            }),
            _ => None,
        };
        Ok(NodeInfo {
            role,
            name: text(1),
            value: value(2)
                .and_then(cf_values::display_text)
                .filter(|text| !text.is_empty())
                .map(|text| cf_values::truncate(text, MAX_VALUE_CHARS)),
            description: text(3),
            bounds,
            is_enabled: flag(6).unwrap_or(true),
            is_focused: flag(7).unwrap_or(false),
            is_selected: flag(8).unwrap_or(false),
            actions: if include_actions {
                element.actions().unwrap_or_default()
            } else {
                Vec::new()
            },
        })
    }
}

/// A [`UiQuery`] with its text lowered once.
pub(super) struct Matcher {
    text: Option<String>,
    role: Option<String>,
}

impl Matcher {
    pub(super) fn new(query: &UiQuery) -> Self {
        Self {
            text: query
                .text
                .as_deref()
                .map(str::to_lowercase)
                .filter(|text| !text.is_empty()),
            role: query.role.clone().filter(|role| !role.is_empty()),
        }
    }

    pub(super) fn matches(&self, node: &NodeInfo) -> bool {
        if let Some(role) = &self.role
            && node.role != *role
        {
            return false;
        }
        let Some(text) = &self.text else {
            return true;
        };
        [&node.name, &node.value, &node.description]
            .into_iter()
            .flatten()
            .any(|field| field.to_lowercase().contains(text.as_str()))
    }
}

/// Whether a value is numeric, as for sliders, steppers and checkboxes.
pub(super) fn is_number(value: &CFType) -> bool {
    cf_values::float(value).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(role: &str, name: Option<&str>, value: Option<&str>) -> NodeInfo {
        NodeInfo {
            role: role.to_owned(),
            name: name.map(str::to_owned),
            value: value.map(str::to_owned),
            description: None,
            bounds: None,
            is_enabled: true,
            is_focused: false,
            is_selected: false,
            actions: Vec::new(),
        }
    }

    fn query(text: Option<&str>, role: Option<&str>) -> Matcher {
        Matcher::new(&UiQuery {
            text: text.map(str::to_owned),
            role: role.map(str::to_owned),
        })
    }

    #[test]
    fn matches_text_case_insensitively_in_any_field() {
        let save = node("AXButton", Some("Save As…"), None);
        let field = node("AXTextField", None, Some("Hello WORLD"));
        assert!(query(Some("save"), None).matches(&save));
        assert!(query(Some("world"), None).matches(&field));
        assert!(!query(Some("open"), None).matches(&save));
    }

    #[test]
    fn matches_the_role_exactly() {
        let save = node("AXButton", Some("Save"), None);
        assert!(query(None, Some("AXButton")).matches(&save));
        assert!(!query(None, Some("axbutton")).matches(&save));
        assert!(query(Some("sav"), Some("AXButton")).matches(&save));
        assert!(!query(Some("sav"), Some("AXMenuItem")).matches(&save));
    }

    #[test]
    fn an_empty_query_matches_everything() {
        assert!(query(Some(""), Some("")).matches(&node("AXGroup", None, None)));
    }
}
