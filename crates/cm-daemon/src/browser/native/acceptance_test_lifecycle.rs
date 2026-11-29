use super::super::runtime_cdp::Cdp;
use super::Result;
use crate::browser::runtime::Session;
use cm_platform::ProcessIdentity;
use serde_json::json;
use std::collections::BTreeSet;
use std::io;
use std::time::Duration;

pub(super) async fn processes(cdp: &mut Cdp) -> Result<Vec<ProcessIdentity>> {
    let value = cdp
        .call("SystemInfo.getProcessInfo", json!({}), None)
        .await?;
    let rows = value["processInfo"]
        .as_array()
        .filter(|rows| !rows.is_empty() && rows.len() <= 64)
        .ok_or("missing or excessive real browser processes")?;
    let mut seen = BTreeSet::new();
    let mut found_main = false;
    let mut processes = Vec::new();
    for row in rows {
        let pid = row["id"]
            .as_u64()
            .and_then(|pid| u32::try_from(pid).ok())
            .filter(|pid| seen.insert(*pid))
            .ok_or("invalid or duplicate real browser process")?;
        if let Some(identity) = ProcessIdentity::of(pid)? {
            found_main |= row["type"] == "browser";
            processes.push(identity);
        }
    }
    if !found_main {
        return Err("real browser main process has exited".into());
    }
    Ok(processes)
}

pub(super) async fn wait_for_exit(
    browser: &dyn Session,
    identities: &[ProcessIdentity],
) -> Result<bool> {
    let result = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let mut running = false;
            for identity in identities {
                running |= ProcessIdentity::of(identity.pid)?
                    .is_some_and(|current| current.is_same_process(identity));
            }
            if !browser.alive() && !running {
                return Ok::<_, io::Error>(());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    match result {
        Ok(result) => {
            result?;
            Ok(true)
        }
        Err(_) => Ok(false),
    }
}
