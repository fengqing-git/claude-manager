//! `click`, `hover`, `drag`, `scroll`, `type`, `key` and `clipboard`.

use serde::Deserialize;
use serde_json::{Value, json};

use super::position::{Position, owner, parse_shot, properties, resolve};
use super::targets::{frontmost, on_desktop};
use super::{Tool, ToolError, ToolResult, object, parse, text, within};
use crate::context::Context;
use crate::platform::{Modifiers, MouseButton, Point, PointerAction, parse_key_combo};

const MAX_TYPED_CHARS: usize = 100_000;

pub(super) const TOOLS: &[Tool] = &[
    Tool {
        name: "click",
        description: "Click on this computer's screen at screenshot pixels (x, y, shot), screen \
            coordinates or an element's centre. Left by default; `count` 2 double-clicks.",
        schema: click_schema,
    },
    Tool {
        name: "hover",
        description: "Move the pointer to a position without clicking (tooltips, hover menus).",
        schema: hover_schema,
    },
    Tool {
        name: "drag",
        description: "Press at `from`, move through `via`, release at `to`. Points are \
            screenshot pixels of `shot` (default: the latest) unless `coordinates` is \"screen\".",
        schema: drag_schema,
    },
    Tool {
        name: "scroll",
        description: "Scroll at a position (default: where the pointer is) by lines: positive \
            `dy` scrolls down, positive `dx` right.",
        schema: scroll_schema,
    },
    Tool {
        name: "type",
        description: "Type text into whatever has keyboard focus, independent of the keyboard \
            layout (Chinese, emoji and symbols included). Use `key` for shortcuts and Enter.",
        schema: type_schema,
    },
    Tool {
        name: "key",
        description: "Press a key or combination such as enter, escape, cmd+s, ctrl+shift+t, \
            alt+f4, f5 or cmd+. (cmd is Command on macOS, the Windows key on Windows).",
        schema: key_schema,
    },
    Tool {
        name: "clipboard",
        description: "Read or write the clipboard's text.",
        schema: clipboard_schema,
    },
];

fn with_position(extra: Value) -> Value {
    let mut all = properties();
    if let (Some(all), Value::Object(extra)) = (all.as_object_mut(), extra) {
        all.extend(extra);
    }
    object(all, &[])
}

fn modifiers_schema() -> Value {
    json!({
        "type": "array",
        "items": { "type": "string", "enum": ["shift", "ctrl", "alt", "cmd"] },
        "description": "Keys held down: alt is Option on macOS; cmd is Command on macOS, the Windows key on Windows.",
    })
}

fn button_schema() -> Value {
    json!({ "type": "string", "enum": ["left", "right", "middle"], "default": "left" })
}

fn click_schema() -> Value {
    with_position(json!({
        "button": button_schema(),
        "count": { "type": "integer", "minimum": 1, "maximum": 3, "default": 1 },
        "modifiers": modifiers_schema(),
    }))
}

fn hover_schema() -> Value {
    with_position(json!({}))
}

fn point_schema() -> Value {
    json!({
        "type": "object",
        "properties": { "x": { "type": "number" }, "y": { "type": "number" } },
        "required": ["x", "y"],
        "additionalProperties": false,
    })
}

fn drag_schema() -> Value {
    object(
        json!({
            "from": point_schema(),
            "to": point_schema(),
            "via": { "type": "array", "items": point_schema(), "maxItems": 100 },
            "shot": { "type": "string" },
            "coordinates": { "type": "string", "enum": ["screenshot", "screen"], "default": "screenshot" },
            "button": button_schema(),
            "duration_ms": { "type": "integer", "minimum": 0, "maximum": 10000, "default": 300 },
            "modifiers": modifiers_schema(),
        }),
        &["from", "to"],
    )
}

fn scroll_schema() -> Value {
    with_position(json!({
        "dx": { "type": "integer", "minimum": -100, "maximum": 100, "default": 0 },
        "dy": { "type": "integer", "minimum": -100, "maximum": 100, "default": 0 },
    }))
}

fn type_schema() -> Value {
    object(json!({ "text": { "type": "string" } }), &["text"])
}

fn key_schema() -> Value {
    object(
        json!({
            "keys": { "type": "string" },
            "repeat": { "type": "integer", "minimum": 1, "maximum": 100, "default": 1 },
        }),
        &["keys"],
    )
}

fn clipboard_schema() -> Value {
    object(
        json!({
            "action": { "type": "string", "enum": ["read", "write"] },
            "text": { "type": "string", "description": "For `write`." },
        }),
        &["action"],
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClickArguments {
    x: Option<f64>,
    y: Option<f64>,
    shot: Option<String>,
    screen_x: Option<f64>,
    screen_y: Option<f64>,
    element: Option<String>,
    button: Option<ButtonName>,
    count: Option<u32>,
    #[serde(default)]
    modifiers: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HoverArguments {
    x: Option<f64>,
    y: Option<f64>,
    shot: Option<String>,
    screen_x: Option<f64>,
    screen_y: Option<f64>,
    element: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScrollArguments {
    x: Option<f64>,
    y: Option<f64>,
    shot: Option<String>,
    screen_x: Option<f64>,
    screen_y: Option<f64>,
    element: Option<String>,
    #[serde(default)]
    dx: i32,
    #[serde(default)]
    dy: i32,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(deny_unknown_fields)]
struct PointArgument {
    x: f64,
    y: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DragArguments {
    from: PointArgument,
    to: PointArgument,
    #[serde(default)]
    via: Vec<PointArgument>,
    shot: Option<String>,
    coordinates: Option<CoordinateSpace>,
    button: Option<ButtonName>,
    duration_ms: Option<u32>,
    #[serde(default)]
    modifiers: Vec<String>,
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum CoordinateSpace {
    Screenshot,
    Screen,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum ButtonName {
    Left,
    Right,
    Middle,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TypeArguments {
    text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeyArguments {
    keys: String,
    repeat: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClipboardArguments {
    action: ClipboardAction,
    text: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum ClipboardAction {
    Read,
    Write,
}

pub(super) async fn call(name: &str, arguments: &Value, context: &Context) -> Option<ToolResult> {
    Some(match name {
        "click" => click(parse(arguments), context).await,
        "hover" => hover(parse(arguments), context).await,
        "drag" => drag(parse(arguments), context).await,
        "scroll" => scroll(parse(arguments), context).await,
        "type" => type_text(parse(arguments), context).await,
        "key" => key(parse(arguments), context).await,
        "clipboard" => clipboard(parse(arguments), context).await,
        _ => return None,
    })
}

async fn click(arguments: Result<ClickArguments, ToolError>, context: &Context) -> ToolResult {
    let arguments = arguments?;
    let position = Position {
        x: arguments.x,
        y: arguments.y,
        shot: arguments.shot,
        screen_x: arguments.screen_x,
        screen_y: arguments.screen_y,
        element: arguments.element,
    };
    let at = resolve(context, &position)?;
    ensure_reaches(context, owner(context, &position), at).await?;
    let action = PointerAction::Click {
        at,
        button: button(arguments.button),
        count: within("count", arguments.count.unwrap_or(1), 1, 3)?,
        modifiers: modifiers(&arguments.modifiers)?,
    };
    pointer(context, action).await?;
    text(format!(
        "clicked at screen ({}, {})",
        at.x.round(),
        at.y.round()
    ))
}

async fn hover(arguments: Result<HoverArguments, ToolError>, context: &Context) -> ToolResult {
    let arguments = arguments?;
    let to = resolve(
        context,
        &Position {
            x: arguments.x,
            y: arguments.y,
            shot: arguments.shot,
            screen_x: arguments.screen_x,
            screen_y: arguments.screen_y,
            element: arguments.element,
        },
    )?;
    pointer(context, PointerAction::Move { to }).await?;
    text(format!(
        "pointer at screen ({}, {})",
        to.x.round(),
        to.y.round()
    ))
}

async fn drag(arguments: Result<DragArguments, ToolError>, context: &Context) -> ToolResult {
    let arguments = arguments?;
    let is_screen = arguments.coordinates == Some(CoordinateSpace::Screen);
    let shot = arguments.shot.as_deref().map(parse_shot).transpose()?;
    let shown = (!is_screen)
        .then(|| {
            owner(
                context,
                &Position {
                    x: Some(arguments.from.x),
                    y: Some(arguments.from.y),
                    shot: shot.map(|id| format!("s{id}")),
                    ..Position::default()
                },
            )
        })
        .flatten();
    let points = std::iter::once(arguments.from)
        .chain(arguments.via)
        .chain(std::iter::once(arguments.to));
    let mut path = Vec::new();
    for point in points {
        path.push(if is_screen {
            Point {
                x: point.x,
                y: point.y,
            }
        } else {
            resolve(
                context,
                &Position {
                    x: Some(point.x),
                    y: Some(point.y),
                    shot: shot.map(|id| format!("s{id}")),
                    ..Position::default()
                },
            )?
        });
    }
    if let Some(start) = path.first() {
        ensure_reaches(context, shown, *start).await?;
    }
    let action = PointerAction::Drag {
        path,
        button: button(arguments.button),
        duration_ms: within(
            "duration_ms",
            arguments.duration_ms.unwrap_or(300),
            0,
            10_000,
        )?,
        modifiers: modifiers(&arguments.modifiers)?,
    };
    pointer(context, action).await?;
    text("dragged")
}

async fn scroll(arguments: Result<ScrollArguments, ToolError>, context: &Context) -> ToolResult {
    let arguments = arguments?;
    let dx = within("dx", arguments.dx, -100, 100)?;
    let dy = within("dy", arguments.dy, -100, 100)?;
    if dx == 0 && dy == 0 {
        return Err(ToolError::Invalid("give dx, dy or both".into()));
    }
    let position = Position {
        x: arguments.x,
        y: arguments.y,
        shot: arguments.shot,
        screen_x: arguments.screen_x,
        screen_y: arguments.screen_y,
        element: arguments.element,
    };
    let at = if position.is_given() {
        let at = resolve(context, &position)?;
        ensure_reaches(context, owner(context, &position), at).await?;
        at
    } else {
        on_desktop(context, |desktop| desktop.cursor()).await?
    };
    pointer(context, PointerAction::Scroll { at, dx, dy }).await?;
    text("scrolled")
}

async fn type_text(arguments: Result<TypeArguments, ToolError>, context: &Context) -> ToolResult {
    let arguments = arguments?;
    let count = arguments.text.chars().count();
    if count == 0 || count > MAX_TYPED_CHARS {
        return Err(ToolError::Invalid(
            "text must have 1 to 100,000 characters".into(),
        ));
    }
    let _input = context.input.lock().await;
    let into = recipient(context).await;
    on_desktop(context, move |desktop| desktop.type_text(&arguments.text)).await?;
    text(format!("typed {count} characters{into}"))
}

async fn key(arguments: Result<KeyArguments, ToolError>, context: &Context) -> ToolResult {
    let arguments = arguments?;
    let combo =
        parse_key_combo(&arguments.keys).map_err(|error| ToolError::Invalid(error.to_string()))?;
    let repeat = within("repeat", arguments.repeat.unwrap_or(1), 1, 100)?;
    let _input = context.input.lock().await;
    let into = recipient(context).await;
    on_desktop(context, move |desktop| desktop.press_keys(&combo, repeat)).await?;
    text(format!("pressed {}{into}", arguments.keys.trim()))
}

async fn clipboard(
    arguments: Result<ClipboardArguments, ToolError>,
    context: &Context,
) -> ToolResult {
    let arguments = arguments?;
    match arguments.action {
        ClipboardAction::Read => {
            let content = on_desktop(context, |desktop| desktop.clipboard_text()).await?;
            text(content.unwrap_or_else(|| "(the clipboard holds no text)".to_owned()))
        }
        ClipboardAction::Write => {
            let value = arguments
                .text
                .ok_or_else(|| ToolError::Invalid("`write` needs `text`".into()))?;
            let count = value.chars().count();
            on_desktop(context, move |desktop| desktop.set_clipboard_text(&value)).await?;
            text(format!("clipboard holds {count} characters"))
        }
    }
}

/// Refuses input meant for one app's element or window when another app's window is on top
/// at that point and would get it instead.
async fn ensure_reaches(
    context: &Context,
    expected: Option<u32>,
    at: Point,
) -> Result<(), ToolError> {
    let Some(expected) = expected else {
        return Ok(());
    };
    let found = on_desktop(context, move |desktop| desktop.owner_at(at)).await?;
    let Some(found) = found.filter(|found| *found != expected) else {
        return Ok(());
    };
    let apps = on_desktop(context, |desktop| desktop.apps())
        .await
        .unwrap_or_default();
    let name = |pid: u32| {
        apps.iter().find(|app| app.pid == pid).map_or_else(
            || format!("process {pid}"),
            |app| format!("{} (pid {pid})", app.name),
        )
    };
    Err(ToolError::Invalid(format!(
        "{} is covered at screen ({}, {}) by {}, which would get this input instead; bring it \
         forward with app_activate first, or use screen_x/screen_y if a fresh screenshot shows \
         the spot uncovered",
        name(expected),
        at.x.round(),
        at.y.round(),
        name(found)
    )))
}

/// Where keys go now, as " in <app> (pid N)", so a wrong recipient is noticed.
async fn recipient(context: &Context) -> String {
    frontmost(context)
        .await
        .map(|app| format!(" in {} (pid {})", app.name, app.pid))
        .unwrap_or_default()
}

async fn pointer(context: &Context, action: PointerAction) -> Result<(), ToolError> {
    let _input = context.input.lock().await;
    on_desktop(context, move |desktop| desktop.pointer(&action)).await
}

fn button(name: Option<ButtonName>) -> MouseButton {
    match name.unwrap_or(ButtonName::Left) {
        ButtonName::Left => MouseButton::Left,
        ButtonName::Right => MouseButton::Right,
        ButtonName::Middle => MouseButton::Middle,
    }
}

fn modifiers(names: &[String]) -> Result<Modifiers, ToolError> {
    let mut modifiers = Modifiers::default();
    for name in names {
        match name.trim().to_ascii_lowercase().as_str() {
            "shift" => modifiers.shift = true,
            "ctrl" | "control" => modifiers.control = true,
            "alt" | "option" | "opt" => modifiers.alt = true,
            "cmd" | "command" | "meta" | "win" | "super" => modifiers.meta = true,
            other => {
                return Err(ToolError::Invalid(format!("unknown modifier `{other}`")));
            }
        }
    }
    Ok(modifiers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_modifier_names() {
        let parsed = modifiers(&["Shift".into(), "cmd".into()]).unwrap();
        assert!(parsed.shift && parsed.meta && !parsed.alt && !parsed.control);
        assert!(modifiers(&["hyper".into()]).is_err());
    }
}
