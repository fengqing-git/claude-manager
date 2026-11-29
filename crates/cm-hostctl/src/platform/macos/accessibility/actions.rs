//! Acting on an element through Accessibility, without moving the pointer or the focus
//! more than the action itself does.

use objc2_core_foundation::{CFArray, CFBoolean, CFNumber, CFRetained, CFString, CFType};

use super::super::super::{Permission, PlatformError, UiAction};
use super::super::cf_values;
use super::element::{AxFailure, Element};
use super::node;

/// Longest action name accepted; real ones are a few dozen characters.
const MAX_ACTION_NAME: usize = 200;

/// Actions that count as pressing, most specific first.
const PRESS_ACTIONS: [&str; 3] = ["AXPress", "AXConfirm", "AXPick"];

pub(super) fn perform(element: &Element, id: u64, action: &UiAction) -> Result<(), PlatformError> {
    let failed = |failure: AxFailure, what: &str| platform_error(failure, id, what);
    match action {
        UiAction::Press => press(element, id),
        UiAction::Perform(name) => {
            if name.is_empty()
                || name.chars().count() > MAX_ACTION_NAME
                || name.chars().any(char::is_control)
            {
                return Err(PlatformError::Failed(format!(
                    "`{name}` is not an action name"
                )));
            }
            run_action(element, name).map_err(|failure| match failure {
                AxFailure::Unsupported => unsupported(element, name),
                other => failed(other, name),
            })
        }
        UiAction::SetValue(text) => set_value(element, text).map_err(|failure| match failure {
            AxFailure::Unsupported => {
                PlatformError::Failed("this element's value cannot be changed".to_owned())
            }
            other => failed(other, "setting the value"),
        }),
        UiAction::Focus => focus(element).map_err(|failure| failed(failure, "focusing")),
        UiAction::Select => select(element).map_err(|failure| failed(failure, "selecting")),
        UiAction::Expand => expand(element, true).map_err(|failure| failed(failure, "expanding")),
        UiAction::Collapse => {
            expand(element, false).map_err(|failure| failed(failure, "collapsing"))
        }
        UiAction::ScrollIntoView => run_action(element, "AXScrollToVisible")
            .map_err(|failure| failed(failure, "scrolling into view")),
    }
}

fn platform_error(failure: AxFailure, id: u64, what: &str) -> PlatformError {
    match failure {
        AxFailure::Gone => PlatformError::ElementGone(id),
        AxFailure::NotResponding => {
            PlatformError::Failed("the app did not answer in time".to_owned())
        }
        AxFailure::Unsupported => {
            PlatformError::Failed(format!("this element does not support {what}"))
        }
        AxFailure::Disabled => PlatformError::PermissionDenied(Permission::Accessibility),
        AxFailure::Other(code) => {
            PlatformError::Failed(format!("{what} failed (Accessibility error {code})"))
        }
    }
}

/// An action the element refused, naming the ones it has.
fn unsupported(element: &Element, what: &str) -> PlatformError {
    let available = element.actions().unwrap_or_default();
    if available.is_empty() {
        PlatformError::Failed(format!(
            "this element does not support {what} or any other action"
        ))
    } else {
        PlatformError::Failed(format!(
            "this element does not support {what}; it supports {}",
            available.join(", ")
        ))
    }
}

/// Runs an action. An app that opens a modal dialog in response often answers only after
/// the dialog closes, so a late answer from a live app means the action was delivered, not
/// that it failed. No answer from an app that has quit means the element is gone.
fn run_action(element: &Element, name: &str) -> Result<(), AxFailure> {
    match element.perform(name) {
        Err(AxFailure::NotResponding) if element.is_app_alive() => {
            tracing::debug!(action = name, "the app did not answer the action in time");
            Ok(())
        }
        Err(AxFailure::NotResponding) => Err(AxFailure::Gone),
        result => result,
    }
}

fn press(element: &Element, id: u64) -> Result<(), PlatformError> {
    let available = element
        .actions()
        .map_err(|failure| platform_error(failure, id, "pressing"))?;
    let action = PRESS_ACTIONS
        .iter()
        .find(|action| available.iter().any(|name| name == *action))
        .copied()
        .unwrap_or("AXPress");
    run_action(element, action).map_err(|failure| match failure {
        AxFailure::Unsupported => unsupported(element, "pressing"),
        other => platform_error(other, id, "pressing"),
    })
}

/// Numeric controls take a number; everything else takes the text as it is.
fn set_value(element: &Element, text: &str) -> Result<(), AxFailure> {
    let current = element.attribute("AXValue")?;
    let is_numeric = current.as_deref().is_some_and(node::is_number);
    let number = text
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|number| number.is_finite());
    let value: CFRetained<CFType> = match number {
        Some(number) if is_numeric => CFNumber::new_f64(number).into(),
        _ => CFString::from_str(text).into(),
    };
    element.set("AXValue", &value)
}

fn role(element: &Element) -> Result<String, AxFailure> {
    Ok(element
        .attribute("AXRole")?
        .as_deref()
        .and_then(cf_values::string)
        .unwrap_or_default())
}

fn truth(value: bool) -> &'static CFType {
    CFBoolean::new(value).as_ref()
}

/// Windows are raised and made main; other elements take the keyboard focus.
fn focus(element: &Element) -> Result<(), AxFailure> {
    match role(element)?.as_str() {
        "AXApplication" => element.set("AXFrontmost", truth(true)),
        "AXWindow" => {
            let raised = run_action(element, "AXRaise");
            let main = element.set("AXMain", truth(true));
            raised.or(main)
        }
        _ => element
            .set("AXFocused", truth(true))
            .or_else(|_| run_action(element, "AXRaise")),
    }
}

/// Selects `element`, or else the row it sits in: Claude finds a row by its text, which is a
/// cell inside it, as clicking that text would select the row.
fn select(element: &Element) -> Result<(), AxFailure> {
    match select_itself(element) {
        Err(AxFailure::Unsupported) => {
            let mut current = parent(element)?;
            for _ in 0..3 {
                let Some(ancestor) = current else { break };
                if role(&ancestor)? == "AXRow" {
                    return select_itself(&ancestor);
                }
                current = parent(&ancestor)?;
            }
            Err(AxFailure::Unsupported)
        }
        result => result,
    }
}

fn parent(element: &Element) -> Result<Option<Element>, AxFailure> {
    Ok(element
        .attribute("AXParent")?
        .as_deref()
        .and_then(Element::from_value))
}

/// Rows of tables and outlines are selected through their container; tabs and radio
/// buttons by pressing them.
fn select_itself(element: &Element) -> Result<(), AxFailure> {
    if element.is_settable("AXSelected") {
        return element.set("AXSelected", truth(true));
    }
    let role = role(element)?;
    if role == "AXRow"
        && let Some(container) = element
            .attribute("AXParent")?
            .as_deref()
            .and_then(Element::from_value)
    {
        let rows = CFArray::from_objects(&[element.as_value()]);
        return container.set("AXSelectedRows", rows.as_ref());
    }
    match run_action(element, "AXPick") {
        Err(AxFailure::Unsupported) if role == "AXRadioButton" => run_action(element, "AXPress"),
        result => result,
    }
}

/// Outline rows disclose, combo boxes and popovers expand, menus open and close.
fn expand(element: &Element, is_open: bool) -> Result<(), AxFailure> {
    for attribute in ["AXDisclosing", "AXExpanded"] {
        if element.is_settable(attribute) {
            return element.set(attribute, truth(is_open));
        }
    }
    if is_open {
        run_action(element, "AXShowMenu").or_else(|failure| {
            if role(element)? == "AXDisclosureTriangle" {
                run_action(element, "AXPress")
            } else {
                Err(failure)
            }
        })
    } else {
        run_action(element, "AXCancel")
    }
}
