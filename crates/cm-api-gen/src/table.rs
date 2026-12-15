//! Writes `api-table.md`: every method and event with what it grants plugins, for a person to
//! go over.

use std::fmt::Write;

use cm_proto::plugin_api::{Exposed, ExposedEvent};

use crate::model::Api;
use crate::prose::first_sentence;

const HEADER: &str = "\
<!-- 由 just api-gen 產生，不要手改。 -->

# 插件 API 總表

分級寫在 `crates/cm-proto/src/method.rs` 與 `plugin_api.rs`，規則見 [docs/plugins.md](../docs/plugins.md)；\
每個方法的參數與回傳見 [api.json](api.json)。
";

pub fn table(api: &Api, methods: &[Exposed], events: &[ExposedEvent]) -> String {
    let closed: Vec<&Exposed> = methods
        .iter()
        .filter(|entry| entry.exposure.api().is_none())
        .collect();
    let silent: Vec<&str> = events
        .iter()
        .filter(|entry| entry.exposure.api().is_none())
        .map(|entry| entry.event)
        .collect();
    let functions: usize = api
        .interfaces
        .iter()
        .map(|interface| interface.functions.len())
        .sum();

    let mut table = HEADER.to_owned();
    let _ = write!(
        table,
        "\n- 方法：開放 {functions} 個，不開放 {} 個。\n- 事件：開放 {} 種，不開放 {} 種。\n",
        closed.len(),
        api.events.len(),
        silent.len(),
    );

    table.push_str("\n## 開放的方法\n");
    for interface in &api.interfaces {
        let _ = write!(
            table,
            "\n### {}\n\n| 方法 | 能力 | 公開名稱 | 讀寫 | 說明 |\n|---|---|---|---|---|\n",
            interface.name
        );
        for function in &interface.functions {
            let _ = writeln!(
                table,
                "| `{}` | `{}` | `{}` | {} | {} |",
                function.method,
                word(&function.scope),
                function.api,
                word(&function.access),
                cell(&function.docs)
            );
        }
    }

    table.push_str("\n## 不開放的方法\n\n| 方法 | 說明 |\n|---|---|\n");
    for entry in closed {
        let _ = writeln!(table, "| `{}` | {} |", entry.method, cell(entry.docs));
    }

    table.push_str("\n## 開放的事件\n\n| 事件 | 能力 | 公開名稱 | 說明 |\n|---|---|---|---|\n");
    for event in &api.events {
        let _ = writeln!(
            table,
            "| `{}` | `{}` | `{}` | {} |",
            event.event,
            word(&event.scope),
            event.api,
            cell(&event.docs)
        );
    }

    table.push_str("\n## 不開放的事件\n\n");
    for event in silent {
        let _ = writeln!(table, "- `{event}`");
    }
    table
}

/// The name serde gives a scope or an access.
fn word(value: &impl serde::Serialize) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn cell(docs: &str) -> String {
    first_sentence(docs).replace('|', "\\|")
}
