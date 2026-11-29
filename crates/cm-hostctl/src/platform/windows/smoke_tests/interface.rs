//! UI Automation: reading the probe's tree and acting on its controls.

use std::time::Instant;

use super::{Session, fail, node};
use crate::platform::{
    Desktop, ElementRef, PlatformError, TreeLimits, UiAction, UiNode, UiQuery, UiTarget,
};

/// Checks the interface tools and returns the tree, for the input checks to aim with.
pub(super) fn check(session: &mut Session) -> Vec<UiNode> {
    let mut tree = Vec::new();
    session.step("ui_tree", |session| {
        let limits = TreeLimits {
            max_depth: 5,
            max_nodes: 400,
        };
        let target = UiTarget::Window(session.window);
        tree = session.desktop.ui_tree(&target, limits).map_err(fail)?;
        let wanted = [
            ("Button", Some("Press me")),
            ("CheckBox", Some("Check me")),
            // Multi-line edit boxes are Documents to UIA.
            ("Document", None),
            ("ListItem", Some("Beta")),
        ];
        let missing: Vec<_> = wanted
            .iter()
            .filter(|(role, name)| node(&tree, role, *name).is_none())
            .collect();
        let outline: Vec<String> = tree
            .iter()
            .map(|node| {
                let indent = "  ".repeat(node.depth as usize);
                let name = node.name.as_deref().unwrap_or("");
                format!("{indent}{}:{name} {:?}", node.role, node.actions)
            })
            .collect();
        let outline = outline.join("\n");
        missing
            .is_empty()
            .then(|| format!("{} nodes\n{outline}", tree.len()))
            .ok_or(format!("missing {missing:?} in\n{outline}"))
    });
    session.step("ui_tree is bounded by its limits", |session| {
        let limits = TreeLimits {
            max_depth: 1,
            max_nodes: 4,
        };
        let target = UiTarget::App(session.pid);
        let small = session.desktop.ui_tree(&target, limits).map_err(fail)?;
        let ok = small.len() == 4 && small.iter().all(|node| node.depth <= 1);
        ok.then(String::new).ok_or(format!("{small:?}"))
    });
    session.step("ui_find", |session| {
        let query = UiQuery {
            text: Some("press".into()),
            role: Some("Button".into()),
        };
        let target = UiTarget::App(session.pid);
        let found = session.desktop.ui_find(&target, &query, 5).map_err(fail)?;
        (found.len() == 1)
            .then(|| format!("{:?}", found[0]))
            .ok_or(format!("{found:?}"))
    });

    let element = |role: &str, name: Option<&str>| node(&tree, role, name).map(|node| node.element);
    let button = element("Button", Some("Press me"));
    let check = element("CheckBox", Some("Check me"));
    let edit = element("Document", None);
    let beta = element("ListItem", Some("Beta"));
    act(
        session,
        "ui_act press (Invoke)",
        button,
        UiAction::Press,
        "button clicked",
    );
    act(
        session,
        "ui_act press (Toggle)",
        check,
        UiAction::Press,
        "check state=1",
    );
    session.step("ui_act focus", |session| {
        perform(session, edit, UiAction::Focus)?;
        let edit = read_back(session, "Document", None)?;
        edit.is_focused.then(String::new).ok_or(format!("{edit:?}"))
    });
    session.step("ui_act set value", |session| {
        perform(session, edit, UiAction::SetValue("set by uia".into()))?;
        let edit = read_back(session, "Document", None)?;
        (edit.value.as_deref() == Some("set by uia"))
            .then(String::new)
            .ok_or(format!("{edit:?}"))
    });
    session.step("ui_act select", |session| {
        let started = Instant::now();
        perform(session, beta, UiAction::Select)?;
        let took = started.elapsed();
        let beta = read_back(session, "ListItem", Some("Beta"))?;
        beta.is_selected
            .then(|| format!("select took {took:?}"))
            .ok_or(format!("{beta:?}"))
    });
    session.step("ui_act stale element", |session| {
        match session
            .desktop
            .ui_act(ElementRef(u64::MAX), &UiAction::Press)
        {
            Err(PlatformError::ElementGone(_)) => Ok(String::new()),
            other => Err(format!("{other:?}")),
        }
    });
    tree
}

fn act(
    session: &mut Session,
    name: &str,
    element: Option<ElementRef>,
    action: UiAction,
    needle: &str,
) {
    session.step(name, |session| {
        let mark = session.log.mark();
        perform(session, element, action)?;
        session.log.wait(mark, needle)
    });
}

fn perform(
    session: &mut Session,
    element: Option<ElementRef>,
    action: UiAction,
) -> Result<(), String> {
    let element = element.ok_or("element not in the tree")?;
    session.desktop.ui_act(element, &action).map_err(fail)
}

/// The element as UIA reports it now.
fn read_back(session: &mut Session, role: &str, text: Option<&str>) -> Result<UiNode, String> {
    let query = UiQuery {
        text: text.map(Into::into),
        role: Some(role.into()),
    };
    let target = UiTarget::Window(session.window);
    let found = session.desktop.ui_find(&target, &query, 1).map_err(fail)?;
    found.into_iter().next().ok_or(format!("no {role} found"))
}
