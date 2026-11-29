//! UI Automation: element trees, searches and actions.
//!
//! Every cross-process UIA call is bounded by the client's transaction timeout, and a walk
//! by an overall deadline, so a hung app costs seconds instead of freezing the desktop.

#![allow(unsafe_code)]

mod act;
mod failure;
mod node;
mod walk;

use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationCacheRequest,
    IUIAutomationCondition, IUIAutomationElement,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsHungAppWindow};
use windows::core::Interface;

use self::walk::Bounds;
use crate::platform::windows::{access, process, window_list};
use crate::platform::{
    ELEMENT_CAPACITY, ElementCache, ElementRef, PlatformError, TreeLimits, UiAction, UiNode,
    UiQuery, UiTarget,
};

const CONNECTION_TIMEOUT_MS: u32 = 2_000;
const TRANSACTION_TIMEOUT_MS: u32 = 5_000;
const WALK_BUDGET: Duration = Duration::from_secs(15);
const FIND_VISIT_LIMIT: usize = 5_000;
const FIND_DEPTH_LIMIT: u32 = 64;

pub(super) struct Automation {
    client: Option<Client>,
    elements: ElementCache<IUIAutomationElement>,
}

struct Client {
    automation: IUIAutomation,
    request: IUIAutomationCacheRequest,
    condition: IUIAutomationCondition,
}

impl Automation {
    pub(super) fn new() -> Self {
        Self {
            client: None,
            elements: ElementCache::new(ELEMENT_CAPACITY),
        }
    }

    pub(super) fn tree(
        &mut self,
        target: &UiTarget,
        limits: TreeLimits,
    ) -> Result<Vec<UiNode>, PlatformError> {
        let client = connect(&mut self.client)?;
        let bounds = Bounds {
            max_depth: limits.max_depth,
            max_visits: limits.max_nodes,
            deadline: Instant::now() + WALK_BUDGET,
        };
        let visits = walk::breadth_first(client, roots(client, target)?, &bounds, |_| true)?;
        let parents: Vec<Option<usize>> = visits.iter().map(|visit| visit.parent).collect();
        let mut refs: Vec<Option<ElementRef>> = vec![None; visits.len()];
        let mut visits: Vec<Option<walk::Visit>> = visits.into_iter().map(Some).collect();
        let mut nodes = Vec::with_capacity(visits.len());
        for index in walk::depth_first_order(&parents) {
            let Some(visit) = visits[index].take() else {
                continue;
            };
            let facts = node::facts(&visit.element);
            let element = self.elements.insert(visit.element);
            refs[index] = Some(element);
            // Depth-first order puts every parent before its children.
            let parent = visit.parent.and_then(|parent| refs[parent]);
            nodes.push(facts.into_node(element, parent, visit.depth));
        }
        Ok(nodes)
    }

    pub(super) fn find(
        &mut self,
        target: &UiTarget,
        query: &UiQuery,
        limit: usize,
    ) -> Result<Vec<UiNode>, PlatformError> {
        let client = connect(&mut self.client)?;
        let bounds = Bounds {
            max_depth: FIND_DEPTH_LIMIT,
            max_visits: FIND_VISIT_LIMIT,
            deadline: Instant::now() + WALK_BUDGET,
        };
        let mut found = Vec::new();
        walk::breadth_first(client, roots(client, target)?, &bounds, |visit| {
            let facts = node::facts(&visit.element);
            if facts.matches(query) {
                found.push((visit.element.clone(), visit.depth, facts));
            }
            found.len() < limit
        })?;
        Ok(found
            .into_iter()
            .map(|(element, depth, facts)| {
                let element = self.elements.insert(element);
                facts.into_node(element, None, depth)
            })
            .collect())
    }

    pub(super) fn act(
        &mut self,
        element: ElementRef,
        action: &UiAction,
    ) -> Result<(), PlatformError> {
        let handle = self
            .elements
            .get(element)
            .ok_or(PlatformError::ElementGone(element.0))?;
        act::perform(handle, action, element.0)
    }
}

fn connect(slot: &mut Option<Client>) -> Result<&Client, PlatformError> {
    if slot.is_none() {
        *slot = Some(Client::new()?);
    }
    slot.as_ref()
        .ok_or(PlatformError::Unsupported("UI Automation"))
}

impl Client {
    fn new() -> Result<Self, PlatformError> {
        let unavailable = |error: windows::core::Error| {
            crate::platform::windows::error::failed("starting UI Automation", &error)
        };
        // SAFETY: COM is initialized on this thread (the desktop joined the MTA first).
        let automation: IUIAutomation = unsafe {
            CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)
                .or_else(|_| CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER))
        }
        .map_err(unavailable)?;
        if let Ok(bounded) = automation.cast::<IUIAutomation2>() {
            // SAFETY: plain setters on a live interface. Without them a hung app would hold
            // a call for 20 s.
            unsafe {
                let _ = bounded.SetConnectionTimeout(CONNECTION_TIMEOUT_MS);
                let _ = bounded.SetTransactionTimeout(TRANSACTION_TIMEOUT_MS);
            }
        }
        // SAFETY: COM calls on the live interface created above.
        let (request, condition) = unsafe {
            let request = automation.CreateCacheRequest().map_err(unavailable)?;
            for property in node::CACHED_PROPERTIES {
                request.AddProperty(property).map_err(unavailable)?;
            }
            (
                request,
                automation.ControlViewCondition().map_err(unavailable)?,
            )
        };
        Ok(Self {
            automation,
            request,
            condition,
        })
    }
}

/// The top-level elements a target names: one window, or every window of an app.
fn roots(client: &Client, target: &UiTarget) -> Result<Vec<IUIAutomationElement>, PlatformError> {
    let windows = match target {
        UiTarget::Window(id) => vec![window_list::window_handle(*id)?],
        UiTarget::App(pid) => app_windows(*pid)?,
        UiTarget::Focused => {
            // SAFETY: no arguments.
            let foreground = unsafe { GetForegroundWindow() };
            if foreground.is_invalid() {
                return Err(PlatformError::NotFound(
                    "an app with keyboard focus".to_owned(),
                ));
            }
            app_windows(window_list::owning_pid(foreground)).unwrap_or_else(|_| vec![foreground])
        }
    };
    windows.into_iter().map(|hwnd| root(client, hwnd)).collect()
}

fn app_windows(pid: u32) -> Result<Vec<HWND>, PlatformError> {
    let windows: Vec<HWND> = window_list::app_windows()?
        .into_iter()
        .filter(|window| window.pid == pid)
        .map(|window| window.hwnd)
        .collect();
    if windows.is_empty() {
        return Err(PlatformError::NotFound(format!(
            "a window of process {pid}"
        )));
    }
    Ok(windows)
}

fn root(client: &Client, hwnd: HWND) -> Result<IUIAutomationElement, PlatformError> {
    // SAFETY: read-only query on a window handle.
    if unsafe { IsHungAppWindow(hwnd) }.as_bool() {
        return Err(PlatformError::Failed(format!(
            "“{}” is not responding, so its interface cannot be read",
            window_list::title(hwnd)
        )));
    }
    // UIPI hides an elevated window's interior; say so instead of returning a bare root.
    let pid = window_list::owning_pid(hwnd);
    if process::is_more_privileged(pid) {
        return Err(access::elevated(&process::app_name(
            process::executable(pid).as_deref(),
        )));
    }
    // SAFETY: COM call on live interfaces; a vanished window just fails.
    unsafe {
        client
            .automation
            .ElementFromHandleBuildCache(hwnd, &client.request)
    }
    .map_err(|error| failure::from_com("reading the window's interface", &error, None))
}
