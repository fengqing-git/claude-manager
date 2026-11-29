//! Moving, clicking, dragging and scrolling the mouse.

use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, MOUSE_EVENT_FLAGS, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE,
    MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL,
};
use windows::Win32::UI::WindowsAndMessaging::WHEEL_DELTA;

use super::{absolute, cursor, mouse_input, path, send, with_modifiers};
use crate::platform::windows::geometry::PixelRect;
use crate::platform::windows::{access, displays};
use crate::platform::{Modifiers, MouseButton, PlatformError, Point, PointerAction};

/// Lets the target see the pointer arrive (hover state) before the button goes down.
const HOVER_PAUSE: Duration = Duration::from_millis(15);
/// Lets the target notice the press before the drag moves, and the end before release.
const DRAG_PAUSE: Duration = Duration::from_millis(40);
const DRAG_STEP: Duration = Duration::from_millis(15);
const MIN_DRAG_STEPS: u32 = 8;
const MAX_DRAG: Duration = Duration::from_secs(30);
const MAX_CLICKS: u32 = 3;
const MAX_NOTCHES: u32 = 200;
/// How long Windows may take to report the pointer where we sent it.
const ARRIVAL_TIMEOUT: Duration = Duration::from_millis(100);
const ARRIVAL_POLL: Duration = Duration::from_millis(2);

pub(in crate::platform::windows) fn pointer(action: &PointerAction) -> Result<(), PlatformError> {
    access::ensure_input_desktop()?;
    let screen = displays::virtual_screen();
    match action {
        PointerAction::Move { to } => arrive(screen, on_screen(screen, *to)?),
        PointerAction::Click {
            at,
            button,
            count,
            modifiers,
        } => click(screen, *at, *button, *count, *modifiers),
        PointerAction::Drag {
            path,
            button,
            duration_ms,
            modifiers,
        } => drag(screen, path, *button, *duration_ms, *modifiers),
        PointerAction::Scroll { at, dx, dy } => scroll(screen, *at, *dx, *dy),
    }
}

fn click(
    screen: PixelRect,
    at: Point,
    button: MouseButton,
    count: u32,
    modifiers: Modifiers,
) -> Result<(), PlatformError> {
    let at = on_screen(screen, at)?;
    access::ensure_can_click(at)?;
    let (down, up) = button_flags(button);
    with_modifiers(modifiers, || {
        arrive(screen, at)?;
        thread::sleep(HOVER_PAUSE);
        // One batch: the clicks share a timestamp and a spot, so Windows reports a double
        // (or triple) click whatever the user's double-click speed.
        let clicks: Vec<INPUT> = (0..count.clamp(1, MAX_CLICKS))
            .flat_map(|_| [button_input(down), button_input(up)])
            .collect();
        send(&clicks)
    })
}

fn drag(
    screen: PixelRect,
    path: &[Point],
    button: MouseButton,
    duration_ms: u32,
    modifiers: Modifiers,
) -> Result<(), PlatformError> {
    if path.len() < 2 {
        return Err(PlatformError::Failed(
            "a drag needs a start and an end point".to_owned(),
        ));
    }
    let path = path
        .iter()
        .map(|&point| on_screen(screen, point))
        .collect::<Result<Vec<_>, _>>()?;
    access::ensure_can_click(path[0])?;
    let (down, up) = button_flags(button);
    let duration = Duration::from_millis(duration_ms.into()).min(MAX_DRAG);
    let steps = ((duration.as_millis() / DRAG_STEP.as_millis()) as u32).max(MIN_DRAG_STEPS);
    let pause = duration / steps;
    with_modifiers(modifiers, || {
        arrive(screen, path[0])?;
        thread::sleep(HOVER_PAUSE);
        send(&[button_input(down)])?;
        let moved = (|| {
            thread::sleep(DRAG_PAUSE);
            for step in 1..=steps {
                let point = path::point_along(&path, f64::from(step) / f64::from(steps));
                send(&[move_to(screen, point)])?;
                thread::sleep(pause);
            }
            thread::sleep(DRAG_PAUSE);
            Ok(())
        })();
        // Release even if a move failed, or the button stays down for the whole desktop.
        let released = send(&[button_input(up)]);
        moved.and(released)
    })
}

fn scroll(screen: PixelRect, at: Point, dx: i32, dy: i32) -> Result<(), PlatformError> {
    let at = on_screen(screen, at)?;
    access::ensure_can_click(at)?;
    arrive(screen, at)?;
    thread::sleep(HOVER_PAUSE);
    let notch = WHEEL_DELTA as i32;
    // The vertical wheel counts up when rolled away from the user, i.e. scrolling up.
    let vertical = (0..dy.unsigned_abs().min(MAX_NOTCHES))
        .map(|_| mouse_input(0, 0, if dy > 0 { -notch } else { notch }, MOUSEEVENTF_WHEEL));
    let horizontal = (0..dx.unsigned_abs().min(MAX_NOTCHES)).map(|_| {
        mouse_input(
            0,
            0,
            if dx > 0 { notch } else { -notch },
            MOUSEEVENTF_HWHEEL,
        )
    });
    let notches: Vec<INPUT> = vertical.chain(horizontal).collect();
    send(&notches)
}

fn on_screen(screen: PixelRect, point: Point) -> Result<Point, PlatformError> {
    let inside = point.x.is_finite()
        && point.y.is_finite()
        && screen.to_rect().contains(Point {
            x: point.x.floor(),
            y: point.y.floor(),
        });
    if inside {
        Ok(point)
    } else {
        Err(PlatformError::Failed(format!(
            "({}, {}) is outside every display",
            point.x, point.y
        )))
    }
}

/// Moves the pointer and waits until Windows reports it there. A program holding the
/// pointer (a virtual machine window that captured the mouse, say) swallows the move
/// without any error, and a click would then land somewhere else.
fn arrive(screen: PixelRect, point: Point) -> Result<(), PlatformError> {
    send(&[move_to(screen, point)])?;
    let target = Point {
        x: point.x.floor(),
        y: point.y.floor(),
    };
    let deadline = Instant::now() + ARRIVAL_TIMEOUT;
    loop {
        let position = cursor()?;
        if position == target {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(PlatformError::Failed(format!(
                "the pointer stayed at ({}, {}) instead of moving to ({}, {}); another program \
                 is holding the mouse, for example a virtual machine window that captured it",
                position.x, position.y, target.x, target.y
            )));
        }
        thread::sleep(ARRIVAL_POLL);
    }
}

fn move_to(screen: PixelRect, point: Point) -> INPUT {
    mouse_input(
        absolute::normalize(point.x, screen.left, screen.width()),
        absolute::normalize(point.y, screen.top, screen.height()),
        0,
        MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
    )
}

/// A button event at wherever the pointer already is.
fn button_input(flags: MOUSE_EVENT_FLAGS) -> INPUT {
    mouse_input(0, 0, 0, flags)
}

fn button_flags(button: MouseButton) -> (MOUSE_EVENT_FLAGS, MOUSE_EVENT_FLAGS) {
    match button {
        MouseButton::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        MouseButton::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        MouseButton::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
    }
}
