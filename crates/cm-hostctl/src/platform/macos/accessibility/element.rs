//! A safe face for `AXUIElement`: reading attributes, performing actions, and the errors.

#![allow(unsafe_code)]

use std::ffi::{c_float, c_void};
use std::ptr::{self, NonNull};
use std::sync::OnceLock;

use objc2_application_services::{AXError, AXUIElement, AXValue, AXValueType};
use objc2_core_foundation::{CFArray, CFRetained, CFString, CFType, CGPoint, CGSize, Type};

/// How long one request to another app may take before we give up on it. A hung app then
/// costs at most this per request instead of freezing the desktop.
pub(super) const MESSAGING_TIMEOUT_SECONDS: c_float = 1.0;

/// Why an Accessibility request did not give an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AxFailure {
    /// The element no longer exists.
    Gone,
    /// The app did not answer within the messaging timeout.
    NotResponding,
    /// The element has no such attribute or action, or refuses the value.
    Unsupported,
    /// Accessibility is not allowed for this process.
    Disabled,
    Other(i32),
}

impl AxFailure {
    fn from_error(error: AXError) -> Self {
        match error {
            AXError::InvalidUIElement => Self::Gone,
            AXError::CannotComplete => Self::NotResponding,
            AXError::APIDisabled => Self::Disabled,
            AXError::AttributeUnsupported
            | AXError::ActionUnsupported
            | AXError::IllegalArgument
            | AXError::NoValue
            | AXError::NotImplemented => Self::Unsupported,
            other => Self::Other(other.0),
        }
    }
}

fn check(error: AXError) -> Result<(), AxFailure> {
    if error == AXError::Success {
        Ok(())
    } else {
        Err(AxFailure::from_error(error))
    }
}

/// A missing value is an answer, not a failure.
fn optional<T>(result: Result<T, AxFailure>) -> Result<Option<T>, AxFailure> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(AxFailure::Unsupported | AxFailure::Other(_)) => Ok(None),
        Err(failure) => Err(failure),
    }
}

#[derive(Clone)]
pub(super) struct Element(CFRetained<AXUIElement>);

impl Element {
    /// The application element of a process; requests to it time out quickly.
    pub(super) fn application(pid: i32) -> Self {
        // SAFETY: AXUIElementCreateApplication accepts any pid; for one that does not exist
        // the element simply answers every request with an error.
        let element = Self(unsafe { AXUIElement::new_application(pid) });
        element.set_timeout(MESSAGING_TIMEOUT_SECONDS);
        element
    }

    pub(super) fn system_wide() -> Self {
        // SAFETY: AXUIElementCreateSystemWide has no preconditions.
        Self(unsafe { AXUIElement::new_system_wide() })
    }

    pub(super) fn set_timeout(&self, seconds: c_float) {
        // SAFETY: the element is a live AXUIElement; the call only stores a number.
        let _ = unsafe { self.0.set_messaging_timeout(seconds) };
    }

    pub(super) fn from_value(value: &CFType) -> Option<Self> {
        value
            .downcast_ref::<AXUIElement>()
            .map(|element| Self(element.retain()))
    }

    pub(super) fn as_value(&self) -> &CFType {
        self.0.as_ref()
    }

    pub(super) fn attribute(&self, name: &str) -> Result<Option<CFRetained<CFType>>, AxFailure> {
        let name = CFString::from_str(name);
        let mut value: *const CFType = ptr::null();
        // SAFETY: `value` is a valid out-pointer; on success it holds a +1 reference.
        let error = unsafe {
            self.0
                .copy_attribute_value(&name, NonNull::from(&mut value))
        };
        optional(check(error)).map(|answered| answered.and_then(|()| take(value)))
    }

    /// Several attributes in one round trip, in the order of `names`. Attributes the element
    /// does not have come back as `None`.
    pub(super) fn attributes(
        &self,
        names: &CFArray<CFString>,
    ) -> Result<Vec<Option<CFRetained<CFType>>>, AxFailure> {
        let mut values: *const CFArray = ptr::null();
        // SAFETY: `names` is an array of CFStrings and `values` a valid out-pointer; on success
        // it holds a +1 reference to an array with one entry per name.
        let error = unsafe {
            self.0.copy_multiple_attribute_values(
                names.as_opaque(),
                objc2_application_services::AXCopyMultipleAttributeOptions::empty(),
                NonNull::from(&mut values),
            )
        };
        check(error)?;
        let Some(values) = take(values) else {
            return Ok(vec![None; names.len()]);
        };
        // SAFETY: the array holds CoreFoundation objects.
        let values: &CFArray<CFType> = unsafe { values.cast_unchecked() };
        values
            .iter()
            .map(|value| match error_value(&value) {
                Some(AXError::InvalidUIElement) => Err(AxFailure::Gone),
                Some(_) => Ok(None),
                None => Ok(Some(value)),
            })
            .collect()
    }

    /// Up to `max` elements of an array attribute such as `AXChildren`.
    pub(super) fn elements(&self, name: &str, max: usize) -> Result<Vec<Element>, AxFailure> {
        if max == 0 {
            return Ok(Vec::new());
        }
        let name = CFString::from_str(name);
        let mut values: *const CFArray = ptr::null();
        let max = isize::try_from(max).unwrap_or(isize::MAX);
        // SAFETY: `values` is a valid out-pointer; on success it holds a +1 reference.
        let error = unsafe {
            self.0
                .copy_attribute_values(&name, 0, max, NonNull::from(&mut values))
        };
        let Some(values) = optional(check(error))?.and_then(|()| take(values)) else {
            return Ok(Vec::new());
        };
        // SAFETY: the array holds CoreFoundation objects.
        let values: &CFArray<CFType> = unsafe { values.cast_unchecked() };
        Ok(values
            .iter()
            .filter_map(|value| Self::from_value(&value))
            .collect())
    }

    pub(super) fn actions(&self) -> Result<Vec<String>, AxFailure> {
        let mut names: *const CFArray = ptr::null();
        // SAFETY: `names` is a valid out-pointer; on success it holds a +1 reference.
        let error = unsafe { self.0.copy_action_names(NonNull::from(&mut names)) };
        let Some(names) = optional(check(error))?.and_then(|()| take(names)) else {
            return Ok(Vec::new());
        };
        // SAFETY: the array holds CoreFoundation objects.
        let names: &CFArray<CFType> = unsafe { names.cast_unchecked() };
        Ok(names
            .iter()
            .filter_map(|name| name.downcast_ref::<CFString>().map(ToString::to_string))
            .collect())
    }

    pub(super) fn perform(&self, action: &str) -> Result<(), AxFailure> {
        let action = CFString::from_str(action);
        // SAFETY: the element is live and `action` a valid CFString.
        check(unsafe { self.0.perform_action(&action) })
    }

    pub(super) fn set(&self, name: &str, value: &CFType) -> Result<(), AxFailure> {
        let name = CFString::from_str(name);
        // SAFETY: the element is live; `name` and `value` are valid CoreFoundation objects.
        check(unsafe { self.0.set_attribute_value(&name, value) })
    }

    pub(super) fn is_settable(&self, name: &str) -> bool {
        let name = CFString::from_str(name);
        let mut settable = 0_u8;
        // SAFETY: `settable` is a valid out-pointer for a Boolean.
        let error = unsafe {
            self.0
                .is_attribute_settable(&name, NonNull::from(&mut settable))
        };
        error == AXError::Success && settable != 0
    }

    /// The element a click at `point` reaches: the topmost one there, of whichever app.
    pub(super) fn at(point: CGPoint) -> Result<Option<Self>, AxFailure> {
        let system = Self::system_wide();
        let mut found: *const AXUIElement = ptr::null();
        // SAFETY: `found` is a valid out-pointer; on success it holds a +1 reference.
        let error = unsafe {
            system.0.copy_element_at_position(
                point.x as c_float,
                point.y as c_float,
                NonNull::from(&mut found),
            )
        };
        optional(check(error)).map(|answered| answered.and_then(|()| take(found).map(Self)))
    }

    pub(super) fn pid(&self) -> Option<libc::pid_t> {
        let mut pid: libc::pid_t = 0;
        // SAFETY: `pid` is a valid out-pointer for a pid_t.
        let error = unsafe { self.0.pid(NonNull::from(&mut pid)) };
        (error == AXError::Success && pid > 0).then_some(pid)
    }

    /// Whether the process behind the element still exists.
    pub(super) fn is_app_alive(&self) -> bool {
        let Some(pid) = self.pid() else {
            return false;
        };
        // SAFETY: signal 0 only checks that the process exists and may be signalled.
        let result = unsafe { libc::kill(pid, 0) };
        result == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }

    /// The window server's id for a window element.
    pub(super) fn window_id(&self) -> Option<u32> {
        let get_window = window_id_function()?;
        let mut id = 0_u32;
        // SAFETY: the function has the signature `window_id_function` documents; the element
        // is live and `id` a valid out-pointer.
        let error = unsafe { get_window(&*self.0, &mut id) };
        (error == AXError::Success && id != 0).then_some(id)
    }
}

/// Sets how long requests to every element may take, as the fallback for elements that did
/// not get their own timeout.
pub(super) fn set_global_timeout() {
    Element::system_wide().set_timeout(MESSAGING_TIMEOUT_SECONDS);
}

/// Takes ownership of a +1 reference an Accessibility call returned through an out-pointer.
fn take<T: Type>(pointer: *const T) -> Option<CFRetained<T>> {
    let pointer = NonNull::new(pointer.cast_mut())?;
    // SAFETY: Copy functions return a +1 reference, which CFRetained now owns.
    Some(unsafe { CFRetained::from_raw(pointer) })
}

/// The error a multiple-attribute request put in place of an attribute it could not read.
fn error_value(value: &CFType) -> Option<AXError> {
    let value = value.downcast_ref::<AXValue>()?;
    // SAFETY: AXValueGetType only reads the value.
    if unsafe { value.r#type() } != AXValueType::AXError {
        return None;
    }
    let mut error = AXError(0);
    // SAFETY: the value holds an AXError, and `error` has room for one.
    let is_read = unsafe {
        value.value(
            AXValueType::AXError,
            NonNull::from(&mut error).cast::<c_void>(),
        )
    };
    Some(if is_read { error } else { AXError::Failure })
}

pub(super) fn point(value: &CFType) -> Option<CGPoint> {
    read_value(value, AXValueType::CGPoint)
}

pub(super) fn size(value: &CFType) -> Option<CGSize> {
    read_value(value, AXValueType::CGSize)
}

fn read_value<T: Default>(value: &CFType, kind: AXValueType) -> Option<T> {
    let value = value.downcast_ref::<AXValue>()?;
    // SAFETY: AXValueGetType only reads the value.
    if unsafe { value.r#type() } != kind {
        return None;
    }
    let mut out = T::default();
    // SAFETY: the value holds a `kind`, which the callers pair with the matching Rust type
    // (CGPoint, CGSize), and `out` has room for it.
    let is_read = unsafe { value.value(kind, NonNull::from(&mut out).cast::<c_void>()) };
    is_read.then_some(out)
}

/// `AXError _AXUIElementGetWindow(AXUIElementRef, CGWindowID *)`: private, but the only way to
/// pair an Accessibility window with the window server's id, and stable for many releases.
/// Looked up at run time so a future macOS without it degrades instead of failing to load.
type GetWindow = unsafe extern "C" fn(*const AXUIElement, *mut u32) -> AXError;

fn window_id_function() -> Option<GetWindow> {
    static FUNCTION: OnceLock<Option<GetWindow>> = OnceLock::new();
    *FUNCTION.get_or_init(|| {
        // SAFETY: dlsym with RTLD_DEFAULT only searches the loaded images for the name.
        let symbol = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"_AXUIElementGetWindow".as_ptr()) };
        if symbol.is_null() {
            tracing::warn!("_AXUIElementGetWindow is missing; windows are matched by frame");
            return None;
        }
        // SAFETY: the symbol is the function described on `GetWindow`.
        Some(unsafe { std::mem::transmute::<*mut c_void, GetWindow>(symbol) })
    })
}
