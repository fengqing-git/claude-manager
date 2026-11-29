//! `app_launch`, `app_activate` and `app_quit`.

use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use super::render::rect;
use super::targets::{find_app, frontmost, on_desktop, window};
use super::{Tool, ToolError, ToolResult, object, parse, text, within};
use crate::context::Context;
use crate::platform::{AppTarget, LaunchRequest};

const POLL: Duration = Duration::from_millis(250);
/// How long an activation may take to show, and how often to look.
const ACTIVATION_WAIT: Duration = Duration::from_millis(1500);
const ACTIVATION_POLL: Duration = Duration::from_millis(50);

pub(super) const TOOLS: &[Tool] = &[
    Tool {
        name: "app_launch",
        description: "Open an application on this computer (macOS: .app path or bundle id; \
            Windows: executable path or AppUserModelID) with optional arguments, and wait for \
            its first window. It keeps running after this session.",
        schema: launch_schema,
    },
    Tool {
        name: "app_activate",
        description: "Bring an application or window to the front, so keys and clicks reach it.",
        schema: activate_schema,
    },
    Tool {
        name: "app_quit",
        description: "Quit an application politely and wait for it to end; `force` kills it.",
        schema: quit_schema,
    },
];

fn launch_schema() -> Value {
    object(
        json!({
            "app": { "type": "string" },
            "arguments": { "type": "array", "items": { "type": "string" }, "maxItems": 100 },
            "wait_ms": { "type": "integer", "minimum": 0, "maximum": 60000, "default": 10000 },
        }),
        &["app"],
    )
}

fn activate_schema() -> Value {
    object(
        json!({
            "app": { "type": "string", "description": "Name, bundle id or pid." },
            "window": { "type": "integer" },
        }),
        &[],
    )
}

fn quit_schema() -> Value {
    object(
        json!({
            "app": { "type": "string", "description": "Name, bundle id or pid." },
            "force": { "type": "boolean", "default": false },
            "timeout_ms": { "type": "integer", "minimum": 0, "maximum": 60000, "default": 5000 },
        }),
        &["app"],
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LaunchArguments {
    app: String,
    #[serde(default)]
    arguments: Vec<String>,
    wait_ms: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ActivateArguments {
    app: Option<String>,
    window: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QuitArguments {
    app: String,
    #[serde(default)]
    force: bool,
    timeout_ms: Option<u64>,
}

pub(super) async fn call(name: &str, arguments: &Value, context: &Context) -> Option<ToolResult> {
    Some(match name {
        "app_launch" => launch(parse(arguments), context).await,
        "app_activate" => activate(parse(arguments), context).await,
        "app_quit" => quit(parse(arguments), context).await,
        _ => return None,
    })
}

async fn launch(arguments: Result<LaunchArguments, ToolError>, context: &Context) -> ToolResult {
    let arguments = arguments?;
    if arguments.app.trim().is_empty() {
        return Err(ToolError::Invalid("app is empty".into()));
    }
    let wait = within("wait_ms", arguments.wait_ms.unwrap_or(10_000), 0, 60_000)?;
    let request = LaunchRequest {
        app: arguments.app.trim().to_owned(),
        arguments: arguments.arguments,
    };
    let pid = on_desktop(context, move |desktop| desktop.launch(&request)).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_millis(wait);
    loop {
        let windows = on_desktop(context, |desktop| desktop.windows()).await?;
        if let Some(window) = windows.into_iter().find(|window| window.pid == pid) {
            return text(format!(
                "launched pid {pid}; window {} {:?} at {}",
                window.id,
                window.title,
                rect(&window.bounds)
            ));
        }
        if tokio::time::Instant::now() + POLL > deadline {
            return text(format!("launched pid {pid}; no window yet"));
        }
        tokio::time::sleep(POLL).await;
    }
}

async fn activate(
    arguments: Result<ActivateArguments, ToolError>,
    context: &Context,
) -> ToolResult {
    let arguments = arguments?;
    let pid = match (arguments.window, &arguments.app) {
        (Some(id), _) => window(context, id).await?.pid,
        (None, Some(app)) => find_app(context, app).await?.pid,
        (None, None) => return Err(ToolError::Invalid("give `app` or `window`".into())),
    };
    let target = AppTarget::Pid(pid);
    on_desktop(context, move |desktop| desktop.activate(&target)).await?;
    // The system may accept the request and still keep another app in front.
    let deadline = tokio::time::Instant::now() + ACTIVATION_WAIT;
    loop {
        let front = frontmost(context).await;
        match front {
            Some(front) if front.pid == pid => {
                return text(format!("{} (pid {pid}) is in front", front.name));
            }
            _ if tokio::time::Instant::now() + ACTIVATION_POLL > deadline => {
                let front = front.map_or_else(
                    || "another app".to_owned(),
                    |front| format!("{} (pid {})", front.name, front.pid),
                );
                return Err(ToolError::Invalid(format!(
                    "pid {pid} did not come to the front; {front} still is. Keys would go \
                     there: don't type until this succeeds"
                )));
            }
            _ => tokio::time::sleep(ACTIVATION_POLL).await,
        }
    }
}

async fn quit(arguments: Result<QuitArguments, ToolError>, context: &Context) -> ToolResult {
    let arguments = arguments?;
    let timeout = within(
        "timeout_ms",
        arguments.timeout_ms.unwrap_or(5000),
        0,
        60_000,
    )?;
    let app = find_app(context, &arguments.app).await?;
    let pid = app.pid;
    let force = arguments.force;
    on_desktop(context, move |desktop| {
        desktop.quit(&AppTarget::Pid(pid), force)
    })
    .await?;
    let deadline = tokio::time::Instant::now() + Duration::from_millis(timeout);
    loop {
        let apps = on_desktop(context, |desktop| desktop.apps()).await?;
        if !apps.iter().any(|running| running.pid == pid) {
            return text(format!("{} (pid {pid}) ended", app.name));
        }
        if tokio::time::Instant::now() + POLL > deadline {
            return text(format!(
                "{} (pid {pid}) is still running; it may be asking something, or use force",
                app.name
            ));
        }
        tokio::time::sleep(POLL).await;
    }
}
