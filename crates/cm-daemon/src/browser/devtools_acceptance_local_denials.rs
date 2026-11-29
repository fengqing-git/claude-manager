use serde_json::{Value, json};

use super::driver::Participant;
use super::request_events::{Expected, Kind};
use super::server::Server;
use super::{Config, Result, ensure};

pub(super) async fn exercise(
    config: &Config,
    host: &Server,
    account: &mut Participant,
) -> Result<Value> {
    let mut expected = Vec::new();
    for (kind, path) in [
        (Kind::Fetch, "touch/foreign-fetch"),
        (Kind::Image, "touch/foreign-image"),
        (Kind::Iframe, "touch/foreign-iframe"),
        (Kind::Form, "touch/foreign-form"),
        (Kind::WebSocket, "socket/foreign-websocket"),
    ] {
        let url = host.url(&account.nonce, path);
        expected.push(Expected {
            kind,
            url: if kind == Kind::WebSocket {
                url.replacen("http:", "ws:", 1)
            } else {
                url
            },
        });
    }
    for domain in ["Page", "Network"] {
        account
            .cdp(
                config,
                &format!("foreign-{domain}-enable"),
                &format!("{domain}.enable"),
                json!({}),
                true,
            )
            .await?;
    }
    account
        .cdp(
            config,
            "foreign-iframe-observe",
            "Target.setAutoAttach",
            json!({"autoAttach":true,"waitForDebuggerOnStart":false,"flatten":true,
            "filter":[{"type":"iframe","exclude":false},{"exclude":true}]}),
            true,
        )
        .await?;
    let urls: Vec<_> = expected.iter().map(|item| &item.url).collect();
    let body = SCRIPT.replace("$URLS", &serde_json::to_string(&urls)?);
    let before = host.connections();
    let observed = account.script_with_denials(config, &body, &expected).await;
    let mut cleanup_errors = Vec::new();
    if account
        .cdp(
            config,
            "foreign-iframe-observe-stop",
            "Target.setAutoAttach",
            json!({"autoAttach":false,"waitForDebuggerOnStart":false,"flatten":true}),
            true,
        )
        .await
        .is_err()
    {
        cleanup_errors.push("iframe observer cleanup");
    }
    for domain in ["Network", "Page"] {
        if account
            .cdp(
                config,
                &format!("foreign-{domain}-disable"),
                &format!("{domain}.disable"),
                json!({}),
                true,
            )
            .await
            .is_err()
        {
            cleanup_errors.push(domain);
        }
    }
    let mut report = match observed {
        Ok(report) => report,
        Err(error) => {
            return Err(std::io::Error::other(format!(
                "{error}; observation cleanup failures: {cleanup_errors:?}"
            ))
            .into());
        }
    };
    ensure(
        cleanup_errors.is_empty(),
        "denial observation cleanup failed",
    )?;
    let after = host.connections();
    ensure(
        after == before,
        "an external-origin request reached the host TCP listener",
    )?;
    report["host_connections_before"] = before.into();
    report["host_connections_after"] = after.into();
    report["host_connections_unchanged"] = true.into();
    account
        .script(
            config,
            "foreign-request-nodes-cleanup",
            "for(const node of window.cmDeniedNodes??[])node.remove();delete window.cmDeniedNodes;",
        )
        .await?;
    config.write_json("foreign-request-verdict.json", &report)?;
    Ok(report)
}

const SCRIPT: &str = r#"
const urls=$URLS;window.cmDeniedNodes=[];
const frame=document.createElement('iframe');frame.src=urls[2];window.cmDeniedNodes.push(frame);document.body.append(frame);
const formFrame=document.createElement('iframe');formFrame.name='cm-owned-denial-form';window.cmDeniedNodes.push(formFrame);document.body.append(formFrame);
const form=document.createElement('form');form.method='POST';form.action=urls[3];form.target=formFrame.name;window.cmDeniedNodes.push(form);document.body.append(form);form.submit();
const bounded=(run)=>new Promise((resolve,reject)=>{
  let settled=false;
  const timer=setTimeout(()=>finish(false,Error('foreign request did not complete')),8000);
  const finish=(ok,value)=>{if(settled)return;settled=true;clearTimeout(timer);ok?resolve(value):reject(value);};
  run(()=>finish(true),error=>finish(false,error));
});
await Promise.all([
    bounded((ok,bad)=>{fetch(urls[0],{mode:'no-cors',cache:'no-store'}).then(()=>bad(Error('foreign fetch succeeded')),error=>error.name==='TypeError'?ok():bad(error));}),
    bounded((ok,bad)=>{const image=new Image();window.cmDeniedNodes.push(image);image.onerror=ok;image.onload=()=>bad(Error('foreign image loaded'));image.src=urls[1];}),
    bounded((ok,bad)=>{const socket=new WebSocket(urls[4]);let failed=false;socket.onerror=()=>{failed=true;};socket.onopen=()=>{socket.close();bad(Error('foreign websocket opened'));};socket.onclose=()=>failed?ok():bad(Error('websocket closed without error'));})
]);
"#;
