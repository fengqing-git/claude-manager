use std::io;
use std::time::Duration;

use serde_json::{Value, json};

use super::{
    Config, Expected, Kind, LIMIT, Matcher, RESERVED_IDS, Result, ensure, frame_tree, frames,
};
use crate::browser::devtools::Connection;

pub(in super::super) async fn collect(
    connection: &mut Connection,
    config: &Config,
    label: &str,
    id: u32,
    session: &str,
    expected: &[Expected],
) -> Result<Value> {
    ensure(
        id.checked_add(RESERVED_IDS).is_some(),
        "denial request IDs exhausted",
    )?;
    Matcher::new(expected)?;
    let network: Vec<_> = expected
        .iter()
        .filter(|item| !matches!(item.kind, Kind::Iframe | Kind::Form))
        .cloned()
        .collect();
    let mut matcher = Matcher::new(&network)?;
    let mut frames = frames::Frames::observing(session, expected, id + 1);
    let mut packets = 0;
    let mut barrier = false;
    let mut documents = Vec::new();
    let result = tokio::time::timeout(Duration::from_secs(12), async {
        connection
            .send(
                &json!({"id":id,"sessionId":session,"method":"Runtime.evaluate",
            "params":{"expression":"true","returnByValue":true}}),
            )
            .await?;
        loop {
            let packet = connection
                .output
                .recv()
                .await
                .ok_or_else(|| io::Error::other("denial observation connection ended"))?;
            packets += 1;
            ensure(packets <= LIMIT, "denial observations exceeded their bound")?;
            for command in frames.feed(&packet.message)? {
                connection.send(&command).await?;
            }
            if packet.message["id"] == id && packet.message["sessionId"] == session {
                ensure(
                    packet.message.get("error").is_none()
                        && packet.message["result"]["result"]["value"] == true,
                    "denial observation barrier failed",
                )?;
                barrier = true;
            } else if packet.message["sessionId"] == session {
                matcher.feed(&packet.message)?;
            }
            if barrier
                && matcher.complete()
                && frames.ready()
                && frames.document_targets().is_some()
            {
                return Ok::<(), Box<dyn std::error::Error + Send + Sync>>(());
            }
        }
    })
    .await
    .unwrap_or_else(|_| {
        Err(io::Error::other("denial observations timed out before every request completed").into())
    });
    let result = match result {
        Ok(()) => {
            let targets = frames
                .document_targets()
                .ok_or("owned frame targets disappeared")?;
            let parsed = url::Url::parse(&expected[0].url)?;
            let nonce = parsed
                .path_segments()
                .and_then(|mut parts| parts.next())
                .ok_or("owned frame path missing")?;
            let mut checked = Ok(());
            for (index, target) in targets.into_iter().enumerate() {
                let snapshot = frame_tree::capture(
                    connection,
                    config,
                    &format!("{label}-child-{index}"),
                    &target.session,
                    nonce,
                    frames.next_id()?,
                )
                .await?;
                match target.verify(&snapshot) {
                    Ok(proof) => documents.push(proof),
                    Err(error) => {
                        checked = Err(error);
                        break;
                    }
                }
            }
            checked
        }
        error => error,
    };
    let report = json!({"v":1,"passed":result.is_ok(),"total_attempts":expected.len(),
        "request_count":network.len(),"requests":matcher.states,"frame_error_documents":documents,
        "barrier_completed":barrier,"packets":packets,"frame_diagnostics":frames.report(),
        "last_owned_event":matcher.last_owned_event,"observations_truncated":packets>LIMIT,
        "failure":result.as_ref().err().map(ToString::to_string)});
    config.write_json(&format!("{label}-foreign-request-denials.json"), &report)?;
    result?;
    Ok(report)
}
