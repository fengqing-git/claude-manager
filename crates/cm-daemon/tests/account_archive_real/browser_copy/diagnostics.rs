use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tracing::field::{Field, Visit};
use tracing::{Event, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::{Context, SubscriberExt};

use super::super::{Result, failed};

const TARGET: &str = "cm_browser_profile_diagnostic";

#[derive(Clone, Default)]
pub(super) struct ProfileDiagnostics(Arc<Mutex<Records>>);

#[derive(Default)]
struct Records {
    codes: Vec<String>,
    dropped: u64,
}

#[derive(Default)]
struct CodeVisitor(Option<String>);

impl Visit for CodeVisitor {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "code"
            && !value.is_empty()
            && value.len() <= 64
            && value
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
        {
            self.0 = Some(value.to_owned());
        }
    }

    fn record_debug(&mut self, _field: &Field, _value: &dyn std::fmt::Debug) {}
}

impl<S: Subscriber> Layer<S> for ProfileDiagnostics {
    fn on_event(&self, event: &Event<'_>, _context: Context<'_, S>) {
        if event.metadata().target() != TARGET {
            return;
        }
        let mut visitor = CodeVisitor::default();
        event.record(&mut visitor);
        let Some(code) = visitor.0 else { return };
        if let Ok(mut records) = self.0.lock() {
            if records.codes.len() < 64 {
                records.codes.push(code);
            } else {
                records.dropped = records.dropped.saturating_add(1);
            }
        }
    }
}

impl ProfileDiagnostics {
    pub fn install() -> Result<Self> {
        let sink = Self::default();
        tracing::subscriber::set_global_default(tracing_subscriber::registry().with(sink.clone()))
            .map_err(|_| failed("fixture_diagnostic_subscriber_exists"))?;
        Ok(sink)
    }

    pub fn snapshot(&self) -> Result<Value> {
        let records = self
            .0
            .lock()
            .map_err(|_| failed("fixture_diagnostic_capture_failed"))?;
        Ok(json!({"target":TARGET,"codes":records.codes,"dropped":records.dropped}))
    }
}

#[test]
fn profile_diagnostics_ignore_other_targets_and_all_payload_fields() {
    let sink = ProfileDiagnostics::default();
    let subscriber = tracing_subscriber::registry().with(sink.clone());
    tracing::subscriber::with_default(subscriber, || {
        tracing::warn!(target: "other", code="unsafe_profile", payload="private secret");
        tracing::warn!(target: TARGET, code="profile_marker_missing", payload="private secret");
        tracing::warn!(target: TARGET, code="private secret or /path");
    });
    assert_eq!(
        sink.snapshot().unwrap(),
        json!({"target":TARGET,"codes":["profile_marker_missing"],"dropped":0})
    );
}
