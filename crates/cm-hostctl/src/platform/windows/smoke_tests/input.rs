//! Mouse, keyboard and clipboard, checked against the probe's event log.

use super::{Session, fail, node};
use crate::platform::{
    Desktop, Modifiers, MouseButton, Point, PointerAction, UiAction, UiNode, parse_key_combo,
};

pub(super) fn check(session: &mut Session, tree: &[UiNode]) {
    let none = Modifiers::default();
    let button = node(tree, "Button", Some("Press me")).and_then(|node| node.bounds);
    if let Some(button) = button {
        let action = click(button.center(), MouseButton::Left, 1, none);
        pointer(session, "click button", action, "button clicked");
    }
    let spot = session.in_pad(50.4, 40.7);
    let exact = format!("mouse ldown x={} y={}", spot.x.floor(), spot.y.floor());
    let single = click(spot, MouseButton::Left, 1, none);
    pointer(session, "click lands on the exact pixel", single, &exact);
    let double = click(spot, MouseButton::Left, 2, none);
    pointer(session, "double click", double, "mouse ldouble");
    let right = click(spot, MouseButton::Right, 1, none);
    pointer(session, "right click", right, "mouse rdown");
    let middle = click(spot, MouseButton::Middle, 1, none);
    pointer(session, "middle click", middle, "mouse mdown");
    let held = Modifiers {
        control: true,
        shift: true,
        ..none
    };
    let modified = click(spot, MouseButton::Left, 1, held);
    pointer(session, "click with modifiers", modified, &exact);
    let (from, to) = (session.in_pad(100.0, 60.0), session.in_pad(400.0, 120.0));
    let drag = PointerAction::Drag {
        path: vec![from, session.in_pad(250.0, 30.0), to],
        button: MouseButton::Left,
        duration_ms: 300,
        modifiers: none,
    };
    pointer(
        session,
        "drag",
        drag,
        &format!("mouse lup x={} y={}", to.x, to.y),
    );
    let down = PointerAction::Scroll {
        at: spot,
        dx: 0,
        dy: 2,
    };
    // Windows may merge the two notches into one -240 message.
    pointer(session, "scroll down", down, "wheel delta=-");
    let right = PointerAction::Scroll {
        at: spot,
        dx: 1,
        dy: 0,
    };
    pointer(session, "scroll right", right, "hwheel delta=120");
    session.step("cursor", |session| {
        let cursor = session.desktop.cursor().map_err(fail)?;
        let expected = Point {
            x: spot.x.floor(),
            y: spot.y.floor(),
        };
        (cursor == expected)
            .then(|| format!("{cursor:?}"))
            .ok_or(format!("{cursor:?}"))
    });

    press(
        session,
        "press ctrl+shift+f5",
        "ctrl+shift+f5",
        1,
        "key vk=0x74 ctrl=1 shift=1 alt=0",
    );
    press(session, "press ? (a shifted symbol)", "?", 1, "char 0x003f");
    press(session, "press enter twice", "enter", 2, "key vk=0x0d");
    let edit = node(tree, "Document", None).map(|node| node.element);
    session.step("type text", |session| {
        let edit = edit.ok_or("no edit box")?;
        let desktop = &mut session.desktop;
        desktop
            .ui_act(edit, &UiAction::SetValue(String::new()))
            .map_err(fail)?;
        desktop.ui_act(edit, &UiAction::Focus).map_err(fail)?;
        let mark = session.log.mark();
        session
            .desktop
            .type_text("typed 中文 😀\nline2")
            .map_err(fail)?;
        session.log.wait(mark, "edit text=typed 中文 😀\\r\\nline2")
    });
    session.step("clipboard", |session| {
        let desktop = &mut session.desktop;
        let original = desktop.clipboard_text().map_err(fail)?;
        let text = "cm-hostctl ✓ 剪貼簿 😀";
        desktop.set_clipboard_text(text).map_err(fail)?;
        let read = desktop.clipboard_text().map_err(fail)?;
        if let Some(original) = original {
            desktop.set_clipboard_text(&original).map_err(fail)?;
        }
        (read.as_deref() == Some(text))
            .then(String::new)
            .ok_or(format!("{read:?}"))
    });
}

fn click(at: Point, button: MouseButton, count: u32, modifiers: Modifiers) -> PointerAction {
    PointerAction::Click {
        at,
        button,
        count,
        modifiers,
    }
}

fn pointer(session: &mut Session, name: &str, action: PointerAction, needle: &str) {
    session.step(name, |session| {
        let mark = session.log.mark();
        session.desktop.pointer(&action).map_err(fail)?;
        let line = session.log.wait(mark, needle)?;
        let modifiers_match = match &action {
            PointerAction::Click { modifiers, .. } if modifiers.control => {
                line.contains("ctrl=1 shift=1")
            }
            _ => true,
        };
        modifiers_match.then_some(line.clone()).ok_or(line)
    });
}

fn press(session: &mut Session, name: &str, combo: &str, repeat: u32, needle: &str) {
    let combo = parse_key_combo(combo).unwrap();
    session.step(name, |session| {
        let mark = session.log.mark();
        session.desktop.press_keys(&combo, repeat).map_err(fail)?;
        session.log.wait(mark, needle)
    });
}
