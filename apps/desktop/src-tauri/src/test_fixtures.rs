//! Daemon values for the shell's tests: accounts and snapshots as the daemon sends them.

use cm_model::InstanceId;
use cm_proto::{InstanceView, Snapshot};
use serde_json::json;

/// An account as `instance.changed` describes it.
pub(crate) fn view(id: InstanceId, slot: u32, name: &str) -> InstanceView {
    serde_json::from_value(json!({
        "instance": {
            "id": id, "slot": slot, "name": name, "color": "blue", "proxyId": null,
            "environment": {"timezone": "Asia/Taipei", "locale": "zh_TW.UTF-8"},
            "resources": {"cpus": 4, "memoryMib": 4096, "diskGib": 32},
            "shareSessions": false, "sortOrder": slot,
            "createdAt": "2026-10-14T10:00:00Z", "updatedAt": "2026-10-14T10:00:00Z"
        },
        "status": {
            "state": {"kind": "stopped"}, "since": "2026-10-14T10:00:00Z", "sessions": 0,
            "pendingRestart": false, "signedInAs": null, "lastError": null
        }
    }))
    .expect("the fixture matches the protocol")
}

/// Everything the daemon knows, with `instances` as its accounts.
pub(crate) fn snapshot(instances: Vec<InstanceView>) -> Snapshot {
    let mut snapshot: Snapshot = serde_json::from_value(json!({
        "system": {
            "daemonVersion": "0.1.0", "protocol": 1, "pid": 1, "profile": "dev",
            "runtime": "fake", "startedAt": "2026-10-14T10:00:00Z",
            "recoveredFromCrash": false, "instances": 0, "running": 0, "sessions": 0,
            "dataDir": "/tmp/cm", "logDir": "/tmp/cm/logs"
        },
        "instances": [], "proxies": [], "folders": [], "preferences": {}
    }))
    .expect("the fixture matches the protocol");
    snapshot.instances = instances;
    snapshot
}
