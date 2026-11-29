//! What Claude learns about an element, read from UI Automation's cache.

#![allow(unsafe_code)]

use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IUIAutomationElement, UIA_BoundingRectanglePropertyId, UIA_ControlTypePropertyId,
    UIA_ExpandCollapseExpandCollapseStatePropertyId, UIA_HasKeyboardFocusPropertyId,
    UIA_HelpTextPropertyId, UIA_IsEnabledPropertyId,
    UIA_IsExpandCollapsePatternAvailablePropertyId, UIA_IsInvokePatternAvailablePropertyId,
    UIA_IsKeyboardFocusablePropertyId, UIA_IsLegacyIAccessiblePatternAvailablePropertyId,
    UIA_IsRangeValuePatternAvailablePropertyId, UIA_IsScrollItemPatternAvailablePropertyId,
    UIA_IsSelectionItemPatternAvailablePropertyId, UIA_IsTogglePatternAvailablePropertyId,
    UIA_IsValuePatternAvailablePropertyId, UIA_LegacyIAccessibleDefaultActionPropertyId,
    UIA_NamePropertyId, UIA_PROPERTY_ID, UIA_RangeValueValuePropertyId,
    UIA_SelectionItemIsSelectedPropertyId, UIA_ToggleToggleStatePropertyId,
    UIA_ValueIsReadOnlyPropertyId, UIA_ValueValuePropertyId,
};
use windows::core::BSTR;

use crate::platform::windows::geometry::PixelRect;
use crate::platform::{ElementRef, Rect, UiNode, UiQuery};

/// Everything [`facts`] reads, fetched in the same cross-process call as the element.
pub(super) const CACHED_PROPERTIES: [UIA_PROPERTY_ID; 22] = [
    UIA_ControlTypePropertyId,
    UIA_NamePropertyId,
    UIA_HelpTextPropertyId,
    UIA_BoundingRectanglePropertyId,
    UIA_IsEnabledPropertyId,
    UIA_HasKeyboardFocusPropertyId,
    UIA_IsKeyboardFocusablePropertyId,
    UIA_IsValuePatternAvailablePropertyId,
    UIA_ValueValuePropertyId,
    UIA_ValueIsReadOnlyPropertyId,
    UIA_IsRangeValuePatternAvailablePropertyId,
    UIA_RangeValueValuePropertyId,
    UIA_IsInvokePatternAvailablePropertyId,
    UIA_IsTogglePatternAvailablePropertyId,
    UIA_ToggleToggleStatePropertyId,
    UIA_IsExpandCollapsePatternAvailablePropertyId,
    UIA_ExpandCollapseExpandCollapseStatePropertyId,
    UIA_IsSelectionItemPatternAvailablePropertyId,
    UIA_SelectionItemIsSelectedPropertyId,
    UIA_IsScrollItemPatternAvailablePropertyId,
    UIA_IsLegacyIAccessiblePatternAvailablePropertyId,
    UIA_LegacyIAccessibleDefaultActionPropertyId,
];

/// UIA's control type names, indexed from UIA_ButtonControlTypeId (50000).
const ROLES: [&str; 41] = [
    "Button",
    "Calendar",
    "CheckBox",
    "ComboBox",
    "Edit",
    "Hyperlink",
    "Image",
    "ListItem",
    "List",
    "Menu",
    "MenuBar",
    "MenuItem",
    "ProgressBar",
    "RadioButton",
    "ScrollBar",
    "Slider",
    "Spinner",
    "StatusBar",
    "Tab",
    "TabItem",
    "Text",
    "ToolBar",
    "ToolTip",
    "Tree",
    "TreeItem",
    "Custom",
    "Group",
    "Thumb",
    "DataGrid",
    "DataItem",
    "Document",
    "SplitButton",
    "Window",
    "Pane",
    "Header",
    "HeaderItem",
    "Table",
    "TitleBar",
    "Separator",
    "SemanticZoom",
    "AppBar",
];
const FIRST_CONTROL_TYPE: i32 = 50_000;

/// Long documents in a value would swamp the tree; Claude can read them other ways.
const TEXT_LIMIT: usize = 2_000;

const TOGGLE_ON: i32 = 1;
const TOGGLE_INDETERMINATE: i32 = 2;
const COLLAPSED: i32 = 0;
const EXPANDED: i32 = 1;
const PARTIALLY_EXPANDED: i32 = 2;

pub(super) struct Facts {
    role: String,
    name: Option<String>,
    value: Option<String>,
    description: Option<String>,
    bounds: Option<Rect>,
    is_enabled: bool,
    is_focused: bool,
    is_selected: bool,
    actions: Vec<String>,
}

/// What an element can do, as UIA patterns.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct Abilities {
    pub(super) is_focusable: bool,
    pub(super) can_invoke: bool,
    pub(super) can_toggle: bool,
    pub(super) expand_state: Option<i32>,
    pub(super) has_writable_value: bool,
    pub(super) can_select: bool,
    pub(super) can_scroll_into_view: bool,
    pub(super) default_action: Option<String>,
}

pub(super) fn facts(element: &IUIAutomationElement) -> Facts {
    // SAFETY: reads of the element's cache, filled by the call that returned it.
    let (control_type, name, help, rect, is_enabled, is_focused) = unsafe {
        (
            element.CachedControlType().map(|id| id.0).unwrap_or(0),
            element.CachedName().ok(),
            element.CachedHelpText().ok(),
            element.CachedBoundingRectangle().ok(),
            element.CachedIsEnabled().is_ok_and(|value| value.as_bool()),
            element
                .CachedHasKeyboardFocus()
                .is_ok_and(|value| value.as_bool()),
        )
    };
    let has_value = flag(element, UIA_IsValuePatternAvailablePropertyId);
    let can_toggle = flag(element, UIA_IsTogglePatternAvailablePropertyId);
    let toggle_state = can_toggle
        .then(|| number(element, UIA_ToggleToggleStatePropertyId))
        .flatten();
    let value = if has_value {
        text(element, UIA_ValueValuePropertyId)
    } else if let Some(state) = toggle_state {
        Some(toggle_word(state).to_owned())
    } else if flag(element, UIA_IsRangeValuePatternAvailablePropertyId) {
        cached(element, UIA_RangeValueValuePropertyId)
            .and_then(|value| f64::try_from(&value).ok())
            .map(|value| value.to_string())
    } else {
        None
    };
    let abilities = Abilities {
        is_focusable: flag(element, UIA_IsKeyboardFocusablePropertyId),
        can_invoke: flag(element, UIA_IsInvokePatternAvailablePropertyId),
        can_toggle,
        expand_state: flag(element, UIA_IsExpandCollapsePatternAvailablePropertyId)
            .then(|| number(element, UIA_ExpandCollapseExpandCollapseStatePropertyId))
            .flatten(),
        has_writable_value: has_value && !flag(element, UIA_ValueIsReadOnlyPropertyId),
        can_select: flag(element, UIA_IsSelectionItemPatternAvailablePropertyId),
        can_scroll_into_view: flag(element, UIA_IsScrollItemPatternAvailablePropertyId),
        default_action: flag(element, UIA_IsLegacyIAccessiblePatternAvailablePropertyId)
            .then(|| text(element, UIA_LegacyIAccessibleDefaultActionPropertyId))
            .flatten(),
    };
    Facts {
        role: role_name(control_type),
        name: name.and_then(|name| non_empty(&name)),
        value,
        description: help.and_then(|help| non_empty(&help)),
        bounds: rect
            .map(PixelRect::from)
            .filter(|rect| !rect.is_empty())
            .map(PixelRect::to_rect),
        is_enabled,
        is_focused,
        is_selected: flag(element, UIA_SelectionItemIsSelectedPropertyId),
        actions: action_names(&abilities),
    }
}

impl Facts {
    /// Case-insensitive text in the name, value or description; role compared whole.
    pub(super) fn matches(&self, query: &UiQuery) -> bool {
        let role_matches = query
            .role
            .as_deref()
            .is_none_or(|role| role.eq_ignore_ascii_case(&self.role));
        let text_matches = query.text.as_deref().is_none_or(|text| {
            let text = text.to_lowercase();
            [&self.name, &self.value, &self.description]
                .into_iter()
                .flatten()
                .any(|field| field.to_lowercase().contains(&text))
        });
        role_matches && text_matches
    }

    pub(super) fn into_node(
        self,
        element: ElementRef,
        parent: Option<ElementRef>,
        depth: u32,
    ) -> UiNode {
        UiNode {
            element,
            parent,
            depth,
            role: self.role,
            name: self.name,
            value: self.value,
            description: self.description,
            bounds: self.bounds,
            is_enabled: self.is_enabled,
            is_focused: self.is_focused,
            is_selected: self.is_selected,
            actions: self.actions,
        }
    }
}

/// The names [`super::act`] accepts for `Perform`, in the order worth trying.
pub(super) fn action_names(abilities: &Abilities) -> Vec<String> {
    let mut names = Vec::new();
    let mut add = |is_available: bool, name: &str| {
        if is_available {
            names.push(name.to_owned());
        }
    };
    add(abilities.can_invoke, "Invoke");
    add(abilities.can_toggle, "Toggle");
    let state = abilities.expand_state;
    add(
        matches!(state, Some(COLLAPSED | PARTIALLY_EXPANDED)),
        "Expand",
    );
    add(
        matches!(state, Some(EXPANDED | PARTIALLY_EXPANDED)),
        "Collapse",
    );
    add(abilities.can_select, "Select");
    add(abilities.has_writable_value, "SetValue");
    add(abilities.is_focusable, "Focus");
    add(abilities.can_scroll_into_view, "ScrollIntoView");
    add(abilities.default_action.is_some(), "DoDefaultAction");
    names
}

pub(super) fn role_name(control_type: i32) -> String {
    usize::try_from(control_type - FIRST_CONTROL_TYPE)
        .ok()
        .and_then(|index| ROLES.get(index))
        .map_or_else(
            || format!("Control{control_type}"),
            |role| (*role).to_owned(),
        )
}

fn toggle_word(state: i32) -> &'static str {
    match state {
        TOGGLE_ON => "on",
        TOGGLE_INDETERMINATE => "mixed",
        _ => "off",
    }
}

fn cached(element: &IUIAutomationElement, property: UIA_PROPERTY_ID) -> Option<VARIANT> {
    // SAFETY: reads the element's cache; the VARIANT is owned and cleared on drop.
    unsafe { element.GetCachedPropertyValue(property) }.ok()
}

/// Unsupported properties come back as a sentinel object, which is no bool.
fn flag(element: &IUIAutomationElement, property: UIA_PROPERTY_ID) -> bool {
    cached(element, property).is_some_and(|value| bool::try_from(&value).unwrap_or(false))
}

fn number(element: &IUIAutomationElement, property: UIA_PROPERTY_ID) -> Option<i32> {
    cached(element, property).and_then(|value| i32::try_from(&value).ok())
}

fn text(element: &IUIAutomationElement, property: UIA_PROPERTY_ID) -> Option<String> {
    cached(element, property)
        .and_then(|value| BSTR::try_from(&value).ok())
        .and_then(|text| non_empty(&text))
}

fn non_empty(text: &BSTR) -> Option<String> {
    let text = text.to_string();
    if text.trim().is_empty() {
        return None;
    }
    Some(match text.char_indices().nth(TEXT_LIMIT) {
        Some((cut, _)) => format!("{}…", &text[..cut]),
        None => text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Accessibility::{
        UIA_AppBarControlTypeId, UIA_ButtonControlTypeId, UIA_EditControlTypeId,
        UIA_WindowControlTypeId,
    };

    #[test]
    fn names_control_types_like_uia() {
        assert_eq!(role_name(UIA_ButtonControlTypeId.0), "Button");
        assert_eq!(role_name(UIA_EditControlTypeId.0), "Edit");
        assert_eq!(role_name(UIA_WindowControlTypeId.0), "Window");
        assert_eq!(role_name(UIA_AppBarControlTypeId.0), "AppBar");
        assert_eq!(role_name(49_999), "Control49999");
        assert_eq!(role_name(0), "Control0");
    }

    #[test]
    fn lists_actions_from_patterns_and_expand_state() {
        let button = Abilities {
            can_invoke: true,
            is_focusable: true,
            ..Abilities::default()
        };
        assert_eq!(action_names(&button), ["Invoke", "Focus"]);
        let collapsed = Abilities {
            expand_state: Some(COLLAPSED),
            ..Abilities::default()
        };
        assert_eq!(action_names(&collapsed), ["Expand"]);
        let leaf = Abilities {
            expand_state: Some(3),
            default_action: Some("Open".into()),
            has_writable_value: true,
            ..Abilities::default()
        };
        assert_eq!(action_names(&leaf), ["SetValue", "DoDefaultAction"]);
    }

    #[test]
    fn matches_text_in_any_field_and_whole_roles() {
        let facts = Facts {
            role: "Button".into(),
            name: Some("Press Me".into()),
            value: None,
            description: Some("Sends the form".into()),
            bounds: None,
            is_enabled: true,
            is_focused: false,
            is_selected: false,
            actions: Vec::new(),
        };
        let query = |text: Option<&str>, role: Option<&str>| UiQuery {
            text: text.map(Into::into),
            role: role.map(Into::into),
        };
        assert!(facts.matches(&query(Some("press"), None)));
        assert!(facts.matches(&query(Some("FORM"), Some("button"))));
        assert!(!facts.matches(&query(Some("press"), Some("Butto"))));
        assert!(!facts.matches(&query(Some("cancel"), None)));
        assert!(facts.matches(&query(None, None)));
    }
}
