use super::{Cdp, Result, ensure};
use serde_json::{Value, json};
use std::time::Duration;

const GATE: &str = "__cmNativeMediaGate";

fn permission_params(origin: &str, name: &str, setting: &str) -> Result<Value> {
    ensure(
        matches!(origin, "https://example.com" | "https://example.org")
            && matches!(name, "camera" | "microphone")
            && matches!(setting, "denied" | "granted"),
        "private media permission must match an exact fixture origin and kind",
    )?;
    Ok(json!({"permission":{"name":name},"setting":setting,
        "origin":"https://example.com","embeddedOrigin":origin}))
}

async fn evaluate(cdp: &mut Cdp, session: &str, world: u32, expression: String) -> Result<Value> {
    let value = cdp.call("Runtime.evaluate", json!({"contextId":world,"expression":expression,
        "awaitPromise":false,"returnByValue":true,"userGesture":true,"allowUnsafeEvalBlockedByCSP":false}),Some(session)).await?;
    ensure(
        value["exceptionDetails"].is_null(),
        "private media gate evaluation failed",
    )?;
    Ok(value["result"]["value"].clone())
}

async fn wait(cdp: &mut Cdp, session: &str, world: u32, nonce: &str, stage: &str) -> Result<Value> {
    let expression = r#"(()=>{const value=globalThis.__cmNativeMediaGate;
      if(value?.nonce!==__NONCE__)throw Error('Private media gate changed');
      return {nonce:value.nonce,stage:value.stage,ready:value.ready||null};})()"#
        .replace("__NONCE__", &serde_json::to_string(nonce)?);
    tokio::time::timeout(Duration::from_secs(26), async {
        for _ in 0..1040 {
            let value = evaluate(cdp, session, world, expression.clone()).await?;
            ensure(
                value["nonce"] == nonce,
                "private media continuation nonce differs",
            )?;
            if value["stage"] == stage || value["stage"] == "complete" {
                return Ok(value);
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        Err("private native media phase exceeded its poll bound".into())
    })
    .await?
}

async fn resume(cdp: &mut Cdp, session: &str, world: u32, nonce: &str, stage: &str) -> Result<()> {
    let expression = r#"(()=>{const gate=globalThis.__cmNativeMediaGate;
      if(gate?.nonce!==__NONCE__||gate.stage!==__STAGE__||typeof gate.resume!=='function')
        throw Error('Private native media continuation is not ready');
      gate.resume(__NONCE__,__STAGE__);return true;})()"#
        .replace("__NONCE__", &serde_json::to_string(nonce)?)
        .replace("__STAGE__", &serde_json::to_string(stage)?);
    ensure(
        evaluate(cdp, session, world, expression).await? == true,
        "native media continuation was not acknowledged",
    )
}

async fn permissions(
    cdp: &mut Cdp,
    origin: &str,
    setting: &str,
    actions: &mut Vec<Value>,
) -> Result<()> {
    let mut outcome = Ok(());
    for name in ["camera", "microphone"] {
        let params = permission_params(origin, name, setting)?;
        match cdp
            .call("Browser.setPermission", params.clone(), None)
            .await
        {
            Ok(value) => actions.push(json!({"params":params,"result":value})),
            Err(error) => outcome = Err(error),
        }
    }
    outcome.map_err(Into::into)
}

pub(super) async fn run(
    cdp: &mut Cdp,
    session: &str,
    world: u32,
    sample: &str,
    native: &Value,
) -> Result<(Value, Value)> {
    let origin = native["origin"]
        .as_str()
        .ok_or("native media origin missing")?;
    permission_params(origin, "camera", "granted")?;
    ensure(
        world > 0 && native["executionContextId"] == world,
        "native media lifecycle context differs from the proven document",
    )?;
    let nonce = cm_model::InstanceId::generate()
        .as_uuid()
        .simple()
        .to_string();
    let expression = r#"(()=>{if(globalThis.__cmNativeMediaGate)throw Error('Private media gate already exists');
      const gate={nonce:__NONCE__,stage:'starting',ready:null,result:null,error:null};
      globalThis.__cmNativeMediaGate=gate;
      Promise.resolve((__SAMPLE__)(__OPTIONS__)).then(value=>{gate.result=value;gate.stage='complete';},
        error=>{gate.error={name:String(error?.name||'Error'),message:String(error?.message||error).slice(0,160)};gate.stage='complete';});
      return {nonce:gate.nonce,started:true};})()"#
        .replace("__NONCE__", &serde_json::to_string(&nonce)?)
        .replace("__SAMPLE__", sample)
        .replace("__OPTIONS__", &json!({"fakeMediaAttested":true,"lifecycleNonce":nonce}).to_string());
    let started = evaluate(cdp, session, world, expression).await?;
    ensure(
        started == json!({"nonce":nonce,"started":true}),
        "private media capture did not start",
    )?;
    let mut actions = Vec::new();
    let mut restore_required = false;
    let mut proof = json!({"version":1,"method":"Browser.setPermission","origin":origin,
        "embeddingOrigin":"https://example.com","targetId":native["targetId"],"frameId":native["frameId"],
        "executionContextId":world,"nonce":nonce,"revokeReady":null,"restoreReady":null});
    let outcome: Result<Value> = async {
        let ready = wait(cdp,session,world,&nonce,"revoke_ready").await?;
        if ready["stage"] == "revoke_ready" {
            proof["revokeReady"] = ready["ready"].clone();
            restore_required = true;
            permissions(cdp,origin,"denied",&mut actions).await?;
            resume(cdp,session,world,&nonce,"revoke_ready").await?;
            let ready = wait(cdp,session,world,&nonce,"restore_ready").await?;
            if ready["stage"] == "restore_ready" {
                proof["restoreReady"] = ready["ready"].clone();
                permissions(cdp,origin,"granted",&mut actions).await?;
                restore_required = false;
                resume(cdp,session,world,&nonce,"restore_ready").await?;
            }
        }
        wait(cdp,session,world,&nonce,"complete").await?;
        let expression = format!("(()=>{{const gate=globalThis.{GATE};if(gate?.nonce!=={}||gate.error)throw Error('Private media capture failed');return gate.result}})()",serde_json::to_string(&nonce)?);
        evaluate(cdp,session,world,expression).await
    }.await;
    let mut cleanup_actions = Vec::new();
    let restored = if restore_required {
        permissions(cdp, origin, "granted", &mut cleanup_actions).await
    } else {
        Ok(())
    };
    let expression = r#"(()=>{const gate=globalThis.__cmNativeMediaGate;
      if(gate?.nonce!==__NONCE__)throw Error('Private media cleanup owner differs');
      gate.abort?.();delete globalThis.__cmNativeMediaGate;return true;})()"#
        .replace("__NONCE__", &serde_json::to_string(&nonce)?);
    let cleanup = evaluate(cdp, session, world, expression).await;
    proof["actions"] = actions.into();
    proof["cleanupActions"] = cleanup_actions.into();
    proof["privateCleanup"] = json!(cleanup.as_ref().is_ok_and(|value| *value == true));
    restored?;
    ensure(cleanup? == true, "private media lifecycle did not clean up")?;
    Ok((outcome?, proof))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_pair_separates_embedding_and_requesting_origins() {
        let value = permission_params("https://example.org", "camera", "denied").unwrap();
        assert_eq!(value["origin"], "https://example.com");
        assert_eq!(value["embeddedOrigin"], "https://example.org");
        assert_eq!(value["permission"]["name"], "camera");
        assert_eq!(value["setting"], "denied");
    }

    #[test]
    fn permissions_reject_wildcards_other_origins_kinds_and_settings() {
        for origin in [
            "*",
            "https://example.net",
            "https://example.com/path",
            "http://example.com",
        ] {
            assert!(permission_params(origin, "camera", "denied").is_err());
        }
        assert!(permission_params("https://example.com", "geolocation", "granted").is_err());
        assert!(permission_params("https://example.com", "camera", "prompt").is_err());
    }
}
