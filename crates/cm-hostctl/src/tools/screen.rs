//! `screenshot`, `displays`, `windows` and `apps`.

use serde::Deserialize;
use serde_json::{Value, json};

use super::render::rect;
use super::shell::empty_schema;
use super::targets::{find_app, front_window, on_desktop, window};
use super::{Content, Tool, ToolError, ToolResult, object, parse, text, within};
use crate::context::Context;
use crate::imaging::{ImageFormat, encode};
use crate::platform::{CaptureTarget, Rect};

pub(super) const TOOLS: &[Tool] = &[
    Tool {
        name: "screenshot",
        description: "Capture this computer's screen: a display (default: the main one), a \
            window, an application's front window, or a region in screen coordinates. The \
            image is scaled to `max_size` pixels on its longer side and comes with a shot id; \
            click and drag accept pixel positions in it with that id.",
        schema: screenshot_schema,
    },
    Tool {
        name: "displays",
        description: "List displays with their bounds in global screen coordinates and scale.",
        schema: empty_schema,
    },
    Tool {
        name: "windows",
        description: "List application windows front to back: id, application, title, bounds \
            in screen coordinates and state. Optionally only one application's.",
        schema: windows_schema,
    },
    Tool {
        name: "apps",
        description: "List running applications with a user interface: pid, name, bundle id \
            or app id, path, and which is active.",
        schema: empty_schema,
    },
];

fn screenshot_schema() -> Value {
    object(
        json!({
            "display": { "type": "integer", "description": "Display id from `displays`." },
            "window": { "type": "integer", "description": "Window id from `windows`." },
            "app": { "type": "string", "description": "Application name, bundle id or pid: its front window." },
            "region": {
                "type": "object",
                "properties": {
                    "x": { "type": "number" }, "y": { "type": "number" },
                    "width": { "type": "number" }, "height": { "type": "number" },
                },
                "required": ["x", "y", "width", "height"],
                "additionalProperties": false,
                "description": "Screen coordinates.",
            },
            "max_size": { "type": "integer", "minimum": 256, "maximum": 4096, "default": 1568 },
            "format": { "type": "string", "enum": ["jpeg", "png"], "default": "jpeg" },
            "quality": { "type": "integer", "minimum": 10, "maximum": 100, "default": 80 },
        }),
        &[],
    )
}

fn windows_schema() -> Value {
    object(json!({ "app": { "type": "string" } }), &[])
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScreenshotArguments {
    display: Option<u32>,
    window: Option<u64>,
    app: Option<String>,
    region: Option<RegionArgument>,
    max_size: Option<u32>,
    format: Option<FormatName>,
    quality: Option<u8>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RegionArgument {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum FormatName {
    Jpeg,
    Png,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WindowsArguments {
    app: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoArguments {}

pub(super) async fn call(name: &str, arguments: &Value, context: &Context) -> Option<ToolResult> {
    Some(match name {
        "screenshot" => screenshot(parse(arguments), context).await,
        "displays" => match parse::<NoArguments>(arguments) {
            Ok(_) => displays(context).await,
            Err(error) => Err(error),
        },
        "windows" => windows(parse(arguments), context).await,
        "apps" => match parse::<NoArguments>(arguments) {
            Ok(_) => apps(context).await,
            Err(error) => Err(error),
        },
        _ => return None,
    })
}

async fn screenshot(
    arguments: Result<ScreenshotArguments, ToolError>,
    context: &Context,
) -> ToolResult {
    let arguments = arguments?;
    let max_size = within("max_size", arguments.max_size.unwrap_or(1568), 256, 4096)?;
    let format = match arguments.format.unwrap_or(FormatName::Jpeg) {
        FormatName::Jpeg => ImageFormat::Jpeg {
            quality: within("quality", arguments.quality.unwrap_or(80), 10, 100)?,
        },
        FormatName::Png => ImageFormat::Png,
    };
    let (target, label, owner) = capture_target(&arguments, context).await?;
    let frame = on_desktop(context, move |desktop| desktop.capture(&target)).await?;
    let bounds = frame.bounds;
    let encoded = tokio::task::spawn_blocking(move || encode(frame, max_size, format))
        .await
        .map_err(|_| ToolError::Invalid("encoding the screenshot failed".into()))??;
    let shot = context
        .shots()
        .add(encoded.width, encoded.height, bounds, owner);
    Ok(vec![
        Content::Image {
            data: encoded.data,
            mime: encoded.mime,
        },
        Content::Text(format!(
            "shot s{}: {}×{} px of {label} at screen {}; click with x/y in these pixels \
             (shot \"s{}\")",
            shot.id,
            shot.width,
            shot.height,
            rect(&bounds),
            shot.id
        )),
    ])
}

/// What to capture, how to name it, and the process whose window it is.
async fn capture_target(
    arguments: &ScreenshotArguments,
    context: &Context,
) -> Result<(CaptureTarget, String, Option<u32>), ToolError> {
    if let Some(id) = arguments.window {
        let window = window(context, id).await?;
        return Ok((
            CaptureTarget::Window(window.id),
            format!("window {} ({})", window.id, window.app),
            Some(window.pid),
        ));
    }
    if let Some(app) = &arguments.app {
        let app = find_app(context, app).await?;
        let window = front_window(context, app.pid).await?;
        return Ok((
            CaptureTarget::Window(window.id),
            format!("{}'s window {}", app.name, window.id),
            Some(app.pid),
        ));
    }
    if let Some(region) = &arguments.region {
        if region.width < 1.0 || region.height < 1.0 {
            return Err(ToolError::Invalid("the region is empty".into()));
        }
        let bounds = Rect {
            x: region.x,
            y: region.y,
            width: region.width,
            height: region.height,
        };
        return Ok((CaptureTarget::Region(bounds), "a region".to_owned(), None));
    }
    let displays = on_desktop(context, |desktop| desktop.displays()).await?;
    let display = match arguments.display {
        Some(id) => displays.into_iter().find(|display| display.id == id),
        None => displays
            .iter()
            .find(|display| display.is_main)
            .or(displays.first())
            .cloned(),
    }
    .ok_or_else(|| ToolError::Invalid("no such display; `displays` lists them".into()))?;
    Ok((
        CaptureTarget::Display(display.id),
        format!("display {}", display.id),
        None,
    ))
}

async fn displays(context: &Context) -> ToolResult {
    let displays = on_desktop(context, |desktop| desktop.displays()).await?;
    let lines: Vec<String> = displays
        .iter()
        .map(|display| {
            format!(
                "display {} · {} · scale {}{}",
                display.id,
                rect(&display.bounds),
                display.scale,
                if display.is_main { " · main" } else { "" }
            )
        })
        .collect();
    text(lines.join("\n"))
}

async fn windows(arguments: Result<WindowsArguments, ToolError>, context: &Context) -> ToolResult {
    let arguments = arguments?;
    let pid = match &arguments.app {
        Some(app) => Some(find_app(context, app).await?.pid),
        None => None,
    };
    let windows = on_desktop(context, |desktop| desktop.windows()).await?;
    let lines: Vec<String> = windows
        .iter()
        .filter(|window| pid.is_none_or(|pid| window.pid == pid))
        .map(|window| {
            let mut line = format!(
                "window {} · {} (pid {}) · {:?} · {}",
                window.id,
                window.app,
                window.pid,
                window.title,
                rect(&window.bounds)
            );
            for (flag, is_set) in [
                ("focused", window.is_focused),
                ("minimized", window.is_minimized),
                ("off screen", !window.is_on_screen && !window.is_minimized),
            ] {
                if is_set {
                    line.push_str(" · ");
                    line.push_str(flag);
                }
            }
            line
        })
        .collect();
    text(if lines.is_empty() {
        "no windows".to_owned()
    } else {
        lines.join("\n")
    })
}

async fn apps(context: &Context) -> ToolResult {
    let apps = on_desktop(context, |desktop| desktop.apps()).await?;
    let lines: Vec<String> = apps
        .iter()
        .map(|app| {
            let mut line = format!("pid {} · {}", app.pid, app.name);
            if let Some(id) = &app.id {
                line.push_str(&format!(" · {id}"));
            }
            if let Some(path) = &app.path {
                line.push_str(&format!(" · {path}"));
            }
            if app.is_active {
                line.push_str(" · active");
            }
            line
        })
        .collect();
    text(lines.join("\n"))
}
