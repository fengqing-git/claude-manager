//! Acting on an element through its UIA patterns, without moving the mouse.

#![allow(unsafe_code)]

use windows::Win32::UI::Accessibility::{
    IUIAutomationElement, IUIAutomationExpandCollapsePattern, IUIAutomationInvokePattern,
    IUIAutomationLegacyIAccessiblePattern, IUIAutomationScrollItemPattern,
    IUIAutomationSelectionItemPattern, IUIAutomationTogglePattern, IUIAutomationValuePattern,
    UIA_ExpandCollapsePatternId, UIA_InvokePatternId, UIA_LegacyIAccessiblePatternId,
    UIA_PATTERN_ID, UIA_ScrollItemPatternId, UIA_SelectionItemPatternId, UIA_TogglePatternId,
    UIA_ValuePatternId,
};
use windows::core::{BSTR, Interface};

use super::failure;
use crate::platform::{PlatformError, UiAction};

pub(super) fn perform(
    element: &IUIAutomationElement,
    action: &UiAction,
    id: u64,
) -> Result<(), PlatformError> {
    let target = Target { element, id };
    match action {
        UiAction::Press => target.press(),
        UiAction::Perform(name) => target.perform_named(name),
        UiAction::SetValue(value) => target.set_value(value),
        UiAction::Focus => target.focus(),
        UiAction::Select => target.select(),
        UiAction::Expand => target.expand(true),
        UiAction::Collapse => target.expand(false),
        UiAction::ScrollIntoView => target.scroll_into_view(),
    }
}

struct Target<'a> {
    element: &'a IUIAutomationElement,
    id: u64,
}

impl Target<'_> {
    /// Invoke, else Toggle, else the MSAA default action: what a click would do.
    fn press(&self) -> Result<(), PlatformError> {
        if let Some(invoke) = self.pattern::<IUIAutomationInvokePattern>(UIA_InvokePatternId)? {
            // SAFETY: COM call on a live pattern interface.
            return self.done("pressing the element", unsafe { invoke.Invoke() });
        }
        if let Some(toggle) = self.pattern::<IUIAutomationTogglePattern>(UIA_TogglePatternId)? {
            // SAFETY: as above.
            return self.done("toggling the element", unsafe { toggle.Toggle() });
        }
        if self.has_default_action()? {
            return self.default_action();
        }
        Err(PlatformError::Failed(
            "the element has no default action; click it instead".to_owned(),
        ))
    }

    fn perform_named(&self, name: &str) -> Result<(), PlatformError> {
        match name.to_ascii_lowercase().as_str() {
            "invoke" => {
                let invoke =
                    self.require::<IUIAutomationInvokePattern>(UIA_InvokePatternId, name)?;
                // SAFETY: COM call on a live pattern interface.
                self.done("invoking the element", unsafe { invoke.Invoke() })
            }
            "toggle" => {
                let toggle =
                    self.require::<IUIAutomationTogglePattern>(UIA_TogglePatternId, name)?;
                // SAFETY: as above.
                self.done("toggling the element", unsafe { toggle.Toggle() })
            }
            "expand" => self.expand(true),
            "collapse" => self.expand(false),
            "select" => self.select(),
            "focus" => self.focus(),
            "scrollintoview" => self.scroll_into_view(),
            "dodefaultaction" => self.default_action(),
            "setvalue" => Err(PlatformError::Failed(
                "SetValue needs the new value; use the set-value action".to_owned(),
            )),
            _ => Err(PlatformError::Failed(format!(
                "unknown action `{name}`; use one listed for the element"
            ))),
        }
    }

    fn set_value(&self, value: &str) -> Result<(), PlatformError> {
        let Some(pattern) = self.pattern::<IUIAutomationValuePattern>(UIA_ValuePatternId)? else {
            return Err(PlatformError::Failed(
                "the element has no value to set; focus it and type instead".to_owned(),
            ));
        };
        // SAFETY: COM call on a live pattern interface.
        if unsafe { pattern.CurrentIsReadOnly() }.is_ok_and(|read_only| read_only.as_bool()) {
            return Err(PlatformError::Failed(
                "the element's value is read-only".to_owned(),
            ));
        }
        // SAFETY: as above; the BSTR lives through the call.
        self.done("setting the value", unsafe {
            pattern.SetValue(&BSTR::from(value))
        })
    }

    fn focus(&self) -> Result<(), PlatformError> {
        // SAFETY: COM call on a live element.
        self.done("focusing the element", unsafe { self.element.SetFocus() })
    }

    fn select(&self) -> Result<(), PlatformError> {
        let item = self
            .require::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId, "Select")?;
        // SAFETY: COM call on a live pattern interface.
        self.done("selecting the element", unsafe { item.Select() })
    }

    fn expand(&self, is_expanding: bool) -> Result<(), PlatformError> {
        let name = if is_expanding { "Expand" } else { "Collapse" };
        let pattern =
            self.require::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId, name)?;
        // SAFETY: COM calls on a live pattern interface.
        let result = unsafe {
            if is_expanding {
                pattern.Expand()
            } else {
                pattern.Collapse()
            }
        };
        self.done("expanding or collapsing the element", result)
    }

    fn scroll_into_view(&self) -> Result<(), PlatformError> {
        let item = self
            .require::<IUIAutomationScrollItemPattern>(UIA_ScrollItemPatternId, "ScrollIntoView")?;
        // SAFETY: COM call on a live pattern interface.
        self.done("scrolling to the element", unsafe { item.ScrollIntoView() })
    }

    fn has_default_action(&self) -> Result<bool, PlatformError> {
        let Some(legacy) =
            self.pattern::<IUIAutomationLegacyIAccessiblePattern>(UIA_LegacyIAccessiblePatternId)?
        else {
            return Ok(false);
        };
        // SAFETY: COM call on a live pattern interface.
        Ok(unsafe { legacy.CurrentDefaultAction() }.is_ok_and(|action| !action.is_empty()))
    }

    fn default_action(&self) -> Result<(), PlatformError> {
        let legacy = self.require::<IUIAutomationLegacyIAccessiblePattern>(
            UIA_LegacyIAccessiblePatternId,
            "DoDefaultAction",
        )?;
        // SAFETY: COM call on a live pattern interface.
        self.done("doing the default action", unsafe {
            legacy.DoDefaultAction()
        })
    }

    /// The pattern, `None` when the element does not support it.
    fn pattern<T: Interface>(&self, pattern: UIA_PATTERN_ID) -> Result<Option<T>, PlatformError> {
        // SAFETY: COM call on a live element; the result is an owned interface.
        match unsafe { self.element.GetCurrentPatternAs::<T>(pattern) } {
            Ok(found) => Ok(Some(found)),
            Err(error) if failure::is_gone(&error) => Err(PlatformError::ElementGone(self.id)),
            Err(error) if failure::is_timeout(&error) => {
                Err(failure::timed_out("reading the element"))
            }
            // Unsupported patterns come back as a null interface.
            Err(_) => Ok(None),
        }
    }

    fn require<T: Interface>(
        &self,
        pattern: UIA_PATTERN_ID,
        name: &str,
    ) -> Result<T, PlatformError> {
        self.pattern(pattern)?
            .ok_or_else(|| PlatformError::Failed(format!("the element does not support {name}")))
    }

    fn done(&self, activity: &str, result: windows::core::Result<()>) -> Result<(), PlatformError> {
        result.map_err(|error| failure::from_com(activity, &error, Some(self.id)))
    }
}
