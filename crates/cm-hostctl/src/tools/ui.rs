//! `ui_tree`, `ui_find`, `ui_act` and `wait_for`.

use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use super::render::{node_line, parse_element, rect};
use super::targets::{on_desktop, ui_owner, ui_target};
use super::{Tool, ToolError, ToolResult, object, parse, text, within};
use crate::context::Context;
use crate::platform::{TreeLimits, UiAction, UiNode, UiQuery};

const POLL: Duration = Duration::from_millis(250);

pub(super) const TOOLS: &[Tool] = &[
    Tool {
        name: "ui_tree",
        description: "Read the interface of an application or window on this computer (default: \
            the focused application) as an element tree from the accessibility API: ids, roles, \
            names, values, bounds in screen coordinates, states and actions. More precise than \
            a screenshot for finding controls; ids work with ui_act and with click's `element`.",
        schema: tree_schema,
    },
    Tool {
        name: "ui_find",
        description: "Find interface elements by text (in name, value or description, case \
            insensitive) and/or role, in an application or window (default: the focused one).",
        schema: find_schema,
    },
    Tool {
        name: "ui_act",
        description: "Act on an element without moving the mouse: press it, run a named \
            action, set its value, focus, select, expand, collapse or scroll it into view.",
        schema: act_schema,
    },
    Tool {
        name: "wait_for",
        description: "Wait until an element (by text and/or role) or a window (by title) \
            appears, or disappears with `gone`, instead of taking screenshots repeatedly.",
        schema: wait_schema,
    },
];

fn target_properties() -> serde_json::Map<String, Value> {
    let mut properties = serde_json::Map::new();
    properties.insert(
        "app".into(),
        json!({ "type": "string", "description": "Application name, bundle id or pid." }),
    );
    properties.insert(
        "window".into(),
        json!({ "type": "integer", "description": "Window id from `windows`." }),
    );
    properties
}

fn tree_schema() -> Value {
    let mut properties = target_properties();
    properties.insert(
        "depth".into(),
        json!({ "type": "integer", "minimum": 1, "maximum": 50, "default": 12 }),
    );
    properties.insert(
        "max_nodes".into(),
        json!({ "type": "integer", "minimum": 1, "maximum": 2000, "default": 400 }),
    );
    object(Value::Object(properties), &[])
}

fn find_schema() -> Value {
    let mut properties = target_properties();
    properties.insert("text".into(), json!({ "type": "string" }));
    properties.insert(
        "role".into(),
        json!({ "type": "string", "description": "Exact role, e.g. AXButton or Button." }),
    );
    properties.insert(
        "limit".into(),
        json!({ "type": "integer", "minimum": 1, "maximum": 500, "default": 50 }),
    );
    object(Value::Object(properties), &[])
}

fn act_schema() -> Value {
    object(
        json!({
            "element": { "type": "string", "description": "Element id such as e12." },
            "action": {
                "type": "string",
                "enum": ["press", "perform", "set_value", "focus", "select", "expand", "collapse", "scroll_into_view"],
            },
            "name": { "type": "string", "description": "For `perform`: one of the element's actions." },
            "value": { "type": "string", "description": "For `set_value`." },
        }),
        &["element", "action"],
    )
}

fn wait_schema() -> Value {
    let mut properties = target_properties();
    properties.insert("text".into(), json!({ "type": "string" }));
    properties.insert("role".into(), json!({ "type": "string" }));
    properties.insert(
        "window_title".into(),
        json!({ "type": "string", "description": "Part of a window title, instead of an element." }),
    );
    properties.insert(
        "gone".into(),
        json!({ "type": "boolean", "default": false }),
    );
    properties.insert(
        "timeout_ms".into(),
        json!({ "type": "integer", "minimum": 100, "maximum": 120000, "default": 10000 }),
    );
    object(Value::Object(properties), &[])
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TreeArguments {
    app: Option<String>,
    window: Option<u64>,
    depth: Option<u32>,
    max_nodes: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FindArguments {
    app: Option<String>,
    window: Option<u64>,
    text: Option<String>,
    role: Option<String>,
    limit: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ActArguments {
    element: String,
    action: ActionName,
    name: Option<String>,
    value: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum ActionName {
    Press,
    Perform,
    SetValue,
    Focus,
    Select,
    Expand,
    Collapse,
    ScrollIntoView,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WaitArguments {
    app: Option<String>,
    window: Option<u64>,
    text: Option<String>,
    role: Option<String>,
    window_title: Option<String>,
    #[serde(default)]
    gone: bool,
    timeout_ms: Option<u64>,
}

pub(super) async fn call(name: &str, arguments: &Value, context: &Context) -> Option<ToolResult> {
    Some(match name {
        "ui_tree" => tree(parse(arguments), context).await,
        "ui_find" => find(parse(arguments), context).await,
        "ui_act" => act(parse(arguments), context).await,
        "wait_for" => wait(parse(arguments), context).await,
        _ => return None,
    })
}

async fn tree(arguments: Result<TreeArguments, ToolError>, context: &Context) -> ToolResult {
    let arguments = arguments?;
    let limits = TreeLimits {
        max_depth: within("depth", arguments.depth.unwrap_or(12), 1, 50)?,
        max_nodes: within("max_nodes", arguments.max_nodes.unwrap_or(400), 1, 2000)?,
    };
    let target = ui_target(context, arguments.app.as_deref(), arguments.window).await?;
    let owner = ui_owner(context, &target).await;
    let nodes = on_desktop(context, move |desktop| desktop.ui_tree(&target, limits)).await?;
    let mut report = describe(context, &nodes, owner);
    if nodes.len() >= limits.max_nodes {
        report.push_str(&format!(
            "\n[stopped at {} elements; raise max_nodes or read a window or ui_find]",
            limits.max_nodes
        ));
    }
    text(report)
}

async fn find(arguments: Result<FindArguments, ToolError>, context: &Context) -> ToolResult {
    let arguments = arguments?;
    let query = query(arguments.text, arguments.role)?;
    let limit = within("limit", arguments.limit.unwrap_or(50), 1, 500)?;
    let target = ui_target(context, arguments.app.as_deref(), arguments.window).await?;
    let owner = ui_owner(context, &target).await;
    let nodes = on_desktop(context, move |desktop| {
        desktop.ui_find(&target, &query, limit)
    })
    .await?;
    if nodes.is_empty() {
        return text("no matching elements");
    }
    text(describe(context, &nodes, owner))
}

async fn act(arguments: Result<ActArguments, ToolError>, context: &Context) -> ToolResult {
    let arguments = arguments?;
    let element = parse_element(&arguments.element)?;
    let action = match arguments.action {
        ActionName::Press => UiAction::Press,
        ActionName::Perform => UiAction::Perform(arguments.name.ok_or_else(|| {
            ToolError::Invalid("`perform` needs `name`, one of the element's actions".into())
        })?),
        ActionName::SetValue => UiAction::SetValue(
            arguments
                .value
                .ok_or_else(|| ToolError::Invalid("`set_value` needs `value`".into()))?,
        ),
        ActionName::Focus => UiAction::Focus,
        ActionName::Select => UiAction::Select,
        ActionName::Expand => UiAction::Expand,
        ActionName::Collapse => UiAction::Collapse,
        ActionName::ScrollIntoView => UiAction::ScrollIntoView,
    };
    let _input = context.input.lock().await;
    on_desktop(context, move |desktop| desktop.ui_act(element, &action)).await?;
    text("done")
}

async fn wait(arguments: Result<WaitArguments, ToolError>, context: &Context) -> ToolResult {
    let arguments = arguments?;
    let timeout = within(
        "timeout_ms",
        arguments.timeout_ms.unwrap_or(10_000),
        100,
        120_000,
    )?;
    let deadline = tokio::time::Instant::now() + Duration::from_millis(timeout);
    let wanted = match arguments.window_title {
        Some(title) => Wanted::Window(title.to_lowercase()),
        None => Wanted::Element(query(arguments.text, arguments.role)?),
    };
    loop {
        let found = match &wanted {
            Wanted::Window(title) => {
                let title = title.clone();
                let windows = on_desktop(context, |desktop| desktop.windows()).await?;
                windows
                    .into_iter()
                    .find(|window| window.title.to_lowercase().contains(&title))
                    .map(|window| {
                        format!(
                            "window {} · {} · {:?} · {}",
                            window.id,
                            window.app,
                            window.title,
                            rect(&window.bounds)
                        )
                    })
            }
            Wanted::Element(query) => {
                let target = ui_target(context, arguments.app.as_deref(), arguments.window).await?;
                let owner = ui_owner(context, &target).await;
                let query = query.clone();
                let nodes =
                    on_desktop(context, move |desktop| desktop.ui_find(&target, &query, 5)).await?;
                (!nodes.is_empty()).then(|| describe(context, &nodes, owner))
            }
        };
        match (found, arguments.gone) {
            (Some(found), false) => return text(found),
            (None, true) => return text("gone"),
            _ => {}
        }
        if tokio::time::Instant::now() + POLL > deadline {
            return Err(ToolError::Invalid(format!(
                "still {} after {timeout} ms",
                if arguments.gone { "there" } else { "not there" }
            )));
        }
        tokio::time::sleep(POLL).await;
    }
}

enum Wanted {
    Window(String),
    Element(UiQuery),
}

fn query(text: Option<String>, role: Option<String>) -> Result<UiQuery, ToolError> {
    let text = text.filter(|text| !text.trim().is_empty());
    let role = role.filter(|role| !role.trim().is_empty());
    if text.is_none() && role.is_none() {
        return Err(ToolError::Invalid("give `text`, `role` or both".into()));
    }
    Ok(UiQuery { text, role })
}

/// The nodes as lines, remembering their positions, and that they belong to `owner`, for
/// clicks by element.
fn describe(context: &Context, nodes: &[UiNode], owner: Option<u32>) -> String {
    context.remember_elements(
        nodes
            .iter()
            .filter_map(|node| node.bounds.map(|bounds| (node.element, bounds))),
        owner,
    );
    let indent_from = nodes.iter().map(|node| node.depth).min().unwrap_or(0);
    nodes
        .iter()
        .map(|node| node_line(node, indent_from))
        .collect::<Vec<_>>()
        .join("\n")
}
