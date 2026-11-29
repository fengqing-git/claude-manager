use super::super::super::super::runtime_cdp::Cdp;
use super::super::super::Result;
use super::super::super::protocol::{Config, ensure};
use super::super::attest;
use super::super::fetch::{Interceptor, Rule, disable};
use super::super::frame_proof::{self, Parent};
use cm_model::InstanceId;
use serde_json::{Value, json};
use std::time::Duration;

const HTML: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../scripts/browser/fingerprint/screen/probe.html"
));
const PROBE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../scripts/browser/fingerprint/screen/probe.js"
));
const CONTRACT: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../scripts/browser/fingerprint/screen/native_click_contract.js"
));

pub(super) struct Fixture {
    pub(super) child_session: String,
    pub(super) child_target: String,
    pub(super) proof: Value,
    pub(super) permissions: Value,
    pub(super) window_id: i64,
    original_html: String,
    interceptor: Interceptor,
}

fn owned_html() -> Result<String> {
    let mut html = HTML.to_owned();
    for (name, source) in [("probe.js", PROBE), ("native_click_contract.js", CONTRACT)] {
        let tag = format!("<script src=\"{name}\"></script>");
        ensure(
            html.matches(&tag).count() == 1 && !source.contains("</script"),
            "native input embedded asset differs from its fixed contract",
        )?;
        html = html.replace(&tag, &format!("<script>{source}</script>"));
    }
    ensure(
        html.len() < 128 * 1024 && !html.contains("<script src="),
        "native input fixture must be bounded and fully owned",
    )?;
    Ok(html)
}

async fn permissions(cdp: &mut Cdp) -> Value {
    let mut rows = Vec::new();
    for origin in ["https://example.com", "https://example.org"] {
        let granted = cdp
            .call(
                "Browser.setPermission",
                json!({"permission":{"name":"window-management"},
            "setting":"granted","origin":origin}),
                None,
            )
            .await;
        rows.push(json!({"origin":origin,"grantAccepted":granted.is_ok(),
            "grantError":granted.err().map(|error| error.to_string().chars().take(160).collect::<String>())}));
    }
    json!(rows)
}

pub(super) async fn setup(
    cdp: &mut Cdp,
    config: &Config,
    account: InstanceId,
    session: &str,
    target: &str,
) -> Result<Fixture> {
    let tree = cdp
        .call("Page.getFrameTree", json!({}), Some(session))
        .await?;
    ensure(
        tree["frameTree"]["frame"]["securityOrigin"] == "https://example.com",
        "native input must use the dedicated example.com document",
    )?;
    let original_html = cdp
        .evaluate(session, "(document.doctype?new XMLSerializer().serializeToString(document.doctype):'')+document.documentElement.outerHTML")
        .await?
        .as_str()
        .filter(|value| value.len() <= 65536)
        .ok_or("bounded original fixture required")?
        .to_owned();
    let permissions = permissions(cdp).await;
    let html = owned_html()?;
    let write = format!(
        "(()=>{{document.open();document.write({});document.close();document.title={};return true}})()",
        serde_json::to_string(&html)?,
        serde_json::to_string(&format!("Native input test {account} phase 1"))?
    );
    ensure(
        cdp.evaluate(session, &write).await? == true,
        "native input document was not installed",
    )?;
    let nonce = InstanceId::generate().as_uuid().simple().to_string();
    let url = format!("https://example.org/?cm_screen_input={nonce}");
    let mut interceptor = Interceptor {
        rules: vec![Rule::new(
            url.clone(),
            "text/html; charset=utf-8",
            html.into_bytes(),
            1,
        )],
    };
    interceptor.enable(cdp, session).await?;
    let create = format!(
        r#"(()=>{{const input=document.querySelector('#childurl');input.value={url};input.readOnly=true;
      document.querySelector('#loadchild').disabled=true;const frame=document.createElement('iframe');
      frame.allow='window-management';frame.src={url};frame.id='cm-native-input-child';
      document.querySelector('#child').replaceChildren(frame);return true;}})()"#,
        url = serde_json::to_string(&url)?
    );
    ensure(
        cdp.evaluate(session, &create).await? == true,
        "native input OOP frame was not created",
    )?;
    let child_target = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            interceptor.drain(cdp).await?;
            let targets = cdp.call("Target.getTargets", json!({}), None).await?;
            if interceptor.count(&url) == 1
                && let Some(row) = targets["targetInfos"]
                    .as_array()
                    .filter(|rows| rows.len() <= 128)
                    .and_then(|rows| {
                        rows.iter()
                            .find(|row| row["type"] == "iframe" && row["url"] == url)
                    })
            {
                return Ok::<_, Box<dyn std::error::Error + Send + Sync>>(
                    row["targetId"]
                        .as_str()
                        .filter(|value| !value.is_empty() && value.len() <= 128)
                        .ok_or("native input OOP target ID missing")?
                        .to_owned(),
                );
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await??;
    ensure(
        child_target != target,
        "native input child must be a real distinct OOP target",
    )?;
    let attached = cdp
        .call(
            "Target.attachToTarget",
            json!({"targetId":child_target,"flatten":true}),
            None,
        )
        .await?;
    let child_session = attached["sessionId"]
        .as_str()
        .filter(|value| !value.is_empty() && value.len() <= 128)
        .ok_or("native input OOP session missing")?
        .to_owned();
    let link = frame_proof::verify(
        cdp,
        config,
        Parent {
            account,
            phase: 1,
            session,
            target,
        },
        &child_session,
        &child_target,
        &url,
        "native_input",
    )
    .await?;
    let renderers = attest::renderers(cdp, config, account, 1).await?;
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            interceptor.drain(cdp).await?;
            let ready = "!!globalThis.cmAccountScreenNativeRecord?.snapshots?.length";
            if cdp.evaluate(session, ready).await? == true
                && cdp.evaluate(&child_session, ready).await? == true
            {
                return Ok::<_, Box<dyn std::error::Error + Send + Sync>>(());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await??;
    let window = cdp
        .call(
            "Browser.getWindowForTarget",
            json!({"targetId":target}),
            None,
        )
        .await?;
    let window_id = window["windowId"]
        .as_i64()
        .ok_or("native input native window ID missing")?;
    cdp.call("Page.bringToFront", json!({}), Some(session))
        .await?;
    let proof = json!({"nonce":nonce,"url":url,"mainTargetId":target,"childTargetId":child_target,
        "frameId":link.child_frame,"type":"iframe","frameTreeLinked":true,"documentFulfilled":true,
        "fulfillCount":interceptor.count(&url),"rendererIdentities":renderers,"targetPidAttributed":false});
    Ok(Fixture {
        child_session,
        child_target,
        proof,
        permissions,
        window_id,
        original_html,
        interceptor,
    })
}

const OBSERVE: &str = r#"(()=>{
 const record=globalThis.cmAccountScreenNativeRecord;
 if(!record)return null;
 for(const key of ['snapshots','events','childMessages','popups'])
   if(!Array.isArray(record[key])||record[key].length>2048)throw Error('native input record bound exceeded');
 const boxes=Array.from(document.querySelectorAll('#targets button'),node=>{
   const box=node.getBoundingClientRect();return {targetIndex:Number(node.dataset.cmTarget),
     x:box.x,y:box.y,width:box.width,height:box.height};});
 const frame=document.querySelector('#cm-native-input-child');
 const box=frame?.getBoundingClientRect();
 return {record,targets:boxes,iframe:box?{x:box.x,y:box.y,width:box.width,height:box.height,
   clientLeft:frame.clientLeft,clientTop:frame.clientTop}:null,
   permission:record.snapshots.at(-1)?.screenDetails||null};})()"#;

pub(super) async fn sample(
    cdp: &mut Cdp,
    fixture: &mut Fixture,
    main: &str,
    target: &str,
) -> Result<Value> {
    fixture.interceptor.drain(cdp).await?;
    let main_value = cdp.evaluate(main, OBSERVE).await?;
    let child = cdp.evaluate(&fixture.child_session, OBSERVE).await?;
    let window = cdp
        .call(
            "Browser.getWindowForTarget",
            json!({"targetId":target}),
            None,
        )
        .await?;
    let processes = cdp
        .call("SystemInfo.getProcessInfo", json!({}), None)
        .await?;
    let browsers: Vec<_> = processes["processInfo"]
        .as_array()
        .filter(|rows| rows.len() <= 64)
        .ok_or("bounded native process list required")?
        .iter()
        .filter(|row| row["type"] == "browser")
        .collect();
    ensure(
        browsers.len() == 1 && browsers[0]["id"].as_u64().is_some(),
        "native input browser PID unavailable",
    )?;
    let validation = validate(cdp, main, &main_value, &child).await?;
    Ok(
        json!({"main":main_value,"oop":child,"window":window,"browserPid":browsers[0]["id"],
        "childTargetId":fixture.child_target,
        "inputContract":validation,"oopProof":fixture.proof,"permissionGrants":fixture.permissions,
        "requiresIndependentNativeReview":true,"acceptancePassed":false}),
    )
}

pub(super) async fn refresh(cdp: &mut Cdp, fixture: &Fixture, main: &str) -> Result<()> {
    let expression = "(async()=>{const record=globalThis.cmAccountScreenNativeRecord;if(!record||record.snapshots.length>=2048)throw Error('native snapshot unavailable');record.snapshots.push(await cmAccountScreenProbe());return true})()";
    for session in [main, fixture.child_session.as_str()] {
        ensure(
            cdp.evaluate(session, expression).await? == true,
            "native input explicit snapshot did not complete",
        )?;
    }
    Ok(())
}

async fn validate(cdp: &mut Cdp, main: &str, main_value: &Value, child: &Value) -> Result<Value> {
    let values = json!({"main":main_value,"child":child});
    let expression = format!(
        r#"(()=>{{const data={};
      const check=(event,expected)=>{{
        return {{type:event.type,targetIndex:event.targetIndex,trusted:event.trusted,actualHit:event.actualHit,
          expectedScreen:expected,screenConsistent:!!expected&&Math.abs(event.screenX-expected.x)<3&&Math.abs(event.screenY-expected.y)<3}};}};
      const selected=value=>(value?.record?.events||[]).filter(event=>event.type==='click'&&Number.isInteger(event.targetIndex));
      const main=selected(data.main).map(event=>check(event,event.expectedScreen));
      const rawChild=selected(data.child);
      const messages=(data.main?.record?.childMessages||[]).filter(row=>row.event&&row.parentContext);
      const child=messages.map(row=>({{...check(row.event,row.parentContext.expectedScreen),
        correlatedWithOop:rawChild.some(event=>event.type===row.event.type&&event.targetIndex===row.event.targetIndex&&
          event.clientX===row.event.clientX&&event.clientY===row.event.clientY&&event.screenX===row.event.screenX&&
          event.screenY===row.event.screenY&&event.trusted===row.event.trusted)}}));
      return {{main,child,coverage:{{main:[...new Set(main.filter(e=>e.trusted&&e.actualHit).map(e=>e.targetIndex))],
        child:[...new Set(child.filter(e=>e.trusted&&e.actualHit).map(e=>e.targetIndex))]}},
        nativeMouseDriverRequired:true,automaticPass:false}};}})()"#,
        serde_json::to_string(&values)?
    );
    Ok(cdp.evaluate(main, &expression).await?)
}

pub(super) async fn cleanup(cdp: &mut Cdp, fixture: Fixture, main: &str) -> Result<()> {
    cdp.call(
        "Target.detachFromTarget",
        json!({"sessionId":fixture.child_session}),
        None,
    )
    .await?;
    disable(cdp, main).await?;
    let restore = format!(
        "(()=>{{document.open();document.write({});document.close();delete globalThis.cmAccountScreenNativeRecord;return true}})()",
        serde_json::to_string(&fixture.original_html)?
    );
    ensure(
        cdp.evaluate(main, &restore).await? == true,
        "native input owned document cleanup failed",
    )?;
    let grants = fixture
        .permissions
        .as_array()
        .ok_or("native input permission proof missing")?;
    for row in grants.iter().filter(|row| row["grantAccepted"] == true) {
        let origin = row["origin"]
            .as_str()
            .ok_or("native input grant origin missing")?;
        cdp.call(
            "Browser.setPermission",
            json!({"permission":{"name":"window-management"},
            "setting":"prompt","origin":origin}),
            None,
        )
        .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_is_fully_owned_and_keeps_native_click_contract() {
        let html = owned_html().unwrap();
        assert!(!html.contains("<script src="));
        assert!(html.contains("event.isTrusted"));
        assert!(html.contains("cmAccountScreenValidateNativeClick"));
        assert!(!html.contains("Input.dispatchMouseEvent"));
    }
}
