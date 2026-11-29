use super::{Cdp, Config, Result, ensure};
use serde_json::{Value, json};
use std::io;
use std::time::Duration;

pub(in super::super) async fn page(cdp: &mut Cdp, config: &Config, url: &str) -> Result<String> {
    let bounded = |value: &Value, limit| {
        value
            .as_str()
            .map(|text| text.chars().take(limit).collect::<String>())
    };
    let mut last_targets = json!([]);
    let mut target_count = 0;
    let mut last_document = Value::Null;
    let outcome: Result<String> = match tokio::time::timeout(Duration::from_secs(45), async {
        let mut attached: Option<(String, String)> = None;
        loop {
            let targets = cdp.call("Target.getTargets", json!({}), None).await?;
            let rows = targets["targetInfos"]
                .as_array()
                .ok_or("missing page targets")?;
            target_count = rows.len();
            last_targets = json!(
                rows.iter()
                    .take(16)
                    .map(|row| json!({
                        "id":bounded(&row["targetId"],128),"type":bounded(&row["type"],32),
                        "url":bounded(&row["url"],2048),"title":bounded(&row["title"],256)
                    }))
                    .collect::<Vec<_>>()
            );
            let target = rows
                .iter()
                .find(|row| row["type"] == "page" && row["url"] == url)
                .or_else(|| {
                    let mut pages = rows.iter().filter(|row| row["type"] == "page");
                    let first = pages.next()?;
                    pages.next().is_none().then_some(first)
                });
            if let Some(target) = target {
                let id = target["targetId"]
                    .as_str()
                    .ok_or("missing page target ID")?;
                if attached.as_ref().is_none_or(|(previous, _)| previous != id) {
                    let value = cdp
                        .call(
                            "Target.attachToTarget",
                            json!({"targetId":id,"flatten":true}),
                            None,
                        )
                        .await?;
                    attached = Some((
                        id.to_owned(),
                        value["sessionId"]
                            .as_str()
                            .ok_or("missing CDP session")?
                            .to_owned(),
                    ));
                }
            }
            if let Some((id, session)) = &attached {
                let state = cdp
                    .evaluate(
                        session,
                        r#"({url:location.href,ready:document.readyState,
                  title:document.title,secure:isSecureContext,
                  chromeErrors:Array.from(new Set((document.body?.innerText?.slice(0,65536)||'')
                    .match(/ERR_[A-Z0-9_]{1,80}/g)||[])).slice(0,8)})"#,
                    )
                    .await?;
                last_document = json!({"targetId":id,"url":bounded(&state["url"],2048),
                    "ready":bounded(&state["ready"],32),"title":bounded(&state["title"],256),
                    "secure":state["secure"].as_bool(),"chromeErrors":state["chromeErrors"]});
                if state["url"] == url && state["ready"] == "complete" {
                    ensure(
                        state["secure"] == true && state["title"] == "Example Domain",
                        "real trusted HTTPS example.com page did not load",
                    )?;
                    return Ok(session.clone());
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    {
        Ok(outcome) => outcome,
        Err(error) => Err(error.into()),
    };
    match outcome {
        Ok(session) => Ok(session),
        Err(error) => {
            let diagnostic = json!({"requested_url":url,"timeout_seconds":45,
                "target_count":target_count,"last_targets":last_targets,"last_document":last_document,
                "failure":error.to_string().chars().take(512).collect::<String>()});
            let saved = config.save("page-diagnostic.json", &diagnostic).is_ok();
            Err(io::Error::other(format!(
                "page failed; diagnostic_saved={saved}: {diagnostic}"
            ))
            .into())
        }
    }
}
