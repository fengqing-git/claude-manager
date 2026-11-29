//! Compact text for what the tools report: cheaper for Claude to read than JSON.

use super::ToolError;
use crate::platform::{ElementRef, Rect, UiNode};

pub(super) fn rect(rect: &Rect) -> String {
    format!(
        "({}, {}, {}×{})",
        rect.x.round(),
        rect.y.round(),
        rect.width.round(),
        rect.height.round()
    )
}

pub(super) fn element_id(element: ElementRef) -> String {
    format!("e{}", element.0)
}

pub(super) fn parse_element(text: &str) -> Result<ElementRef, ToolError> {
    text.trim()
        .strip_prefix('e')
        .and_then(|number| number.parse().ok())
        .map(ElementRef)
        .ok_or_else(|| {
            ToolError::Invalid(format!(
                "`{text}` is not an element id; ui_tree and ui_find give ids such as e12"
            ))
        })
}

/// One element per line, indented by depth: id, role, name, value and state.
pub(super) fn node_line(node: &UiNode, indent_from: u32) -> String {
    let mut line = "  ".repeat(node.depth.saturating_sub(indent_from) as usize);
    line.push_str(&element_id(node.element));
    line.push(' ');
    line.push_str(&node.role);
    if let Some(name) = node.name.as_deref().filter(|name| !name.is_empty()) {
        line.push_str(&format!(" {:?}", clip(name)));
    }
    if let Some(value) = node.value.as_deref().filter(|value| !value.is_empty()) {
        line.push_str(&format!(" value={:?}", clip(value)));
    }
    if let Some(description) = node
        .description
        .as_deref()
        .filter(|text| !text.is_empty() && Some(*text) != node.name.as_deref())
    {
        line.push_str(&format!(" desc={:?}", clip(description)));
    }
    if let Some(bounds) = &node.bounds {
        line.push(' ');
        line.push_str(&rect(bounds));
    }
    for (flag, is_set) in [
        ("disabled", !node.is_enabled),
        ("focused", node.is_focused),
        ("selected", node.is_selected),
    ] {
        if is_set {
            line.push(' ');
            line.push_str(flag);
        }
    }
    if !node.actions.is_empty() {
        line.push_str(" [");
        line.push_str(&node.actions.join(", "));
        line.push(']');
    }
    line
}

fn clip(text: &str) -> String {
    const LIMIT: usize = 200;
    if text.chars().count() <= LIMIT {
        return text.to_owned();
    }
    let mut short: String = text.chars().take(LIMIT).collect();
    short.push('…');
    short
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_one_readable_line_per_element() {
        let node = UiNode {
            element: ElementRef(12),
            parent: Some(ElementRef(3)),
            depth: 3,
            role: "AXButton".into(),
            name: Some("Save".into()),
            value: None,
            description: Some("Save".into()),
            bounds: Some(Rect {
                x: 10.4,
                y: 20.6,
                width: 80.0,
                height: 24.0,
            }),
            is_enabled: false,
            is_focused: true,
            is_selected: false,
            actions: vec!["AXPress".into()],
        };
        assert_eq!(
            node_line(&node, 1),
            "    e12 AXButton \"Save\" (10, 21, 80×24) disabled focused [AXPress]"
        );
        assert_eq!(parse_element(" e12").unwrap(), ElementRef(12));
        assert!(parse_element("12").is_err());
    }
}
