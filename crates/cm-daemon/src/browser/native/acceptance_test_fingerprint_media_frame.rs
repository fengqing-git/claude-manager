use super::super::super::runtime_cdp::Cdp;
use super::super::Result;
use super::super::protocol::Config;
use super::super::protocol::ensure;
use super::frame_proof;
use super::frame_proof::Parent;
use serde_json::{Value, json};
use std::time::Duration;

pub(super) const SAME_ALLOW: &str = "camera 'self'; microphone 'self'; geolocation 'none'";
pub(super) const OOP_ALLOW: &str =
    "camera https://example.org; microphone https://example.org; geolocation 'none'";

pub(super) fn node<'a>(
    tree: &'a Value,
    name: &str,
    depth: usize,
    budget: &mut usize,
) -> Result<Option<&'a Value>> {
    ensure(
        depth <= 16 && *budget > 0,
        "media native frame tree exceeded its bound",
    )?;
    *budget -= 1;
    if tree["frame"]["name"] == name {
        return Ok(Some(&tree["frame"]));
    }
    if let Some(children) = tree.get("childFrames").and_then(Value::as_array) {
        ensure(
            children.len() <= 128,
            "media frame children exceeded their bound",
        )?;
        for child in children {
            if let Some(value) = node(child, name, depth + 1, budget)? {
                return Ok(Some(value));
            }
        }
    }
    Ok(None)
}

pub(super) async fn world(cdp: &mut Cdp, session: &str, frame: &str) -> Result<u32> {
    let value = cdp
        .call(
            "Page.createIsolatedWorld",
            json!({"frameId":frame,
        "worldName":"cm-private-virtual-media"}),
            Some(session),
        )
        .await?;
    value["executionContextId"]
        .as_u64()
        .and_then(|value| u32::try_from(value).ok())
        .filter(|value| *value > 0)
        .ok_or_else(|| "native media execution context is missing".into())
}

fn validate_frame(
    main: &Value,
    frame: &Value,
    target: &str,
    name: &str,
    parent: &str,
) -> Result<()> {
    // CDP derives this field from the about:blank loader URL, not its inherited document origin.
    ensure(
        main["id"] == target
            && main["id"] == parent
            && main["securityOrigin"] == "https://example.com"
            && main["secureContextType"] == "Secure"
            && frame["securityOrigin"] == "://"
            && frame["secureContextType"] == "Secure"
            && frame["url"] == "about:blank"
            && frame["name"] == name
            && frame["parentId"] == parent
            && frame["id"] != main["id"],
        "same-origin native media iframe has wrong origin or parent",
    )
}

fn validate_realm(value: &Value, name: &str) -> Result<()> {
    ensure(
        *value
            == json!({"origin":"https://example.com","locationOrigin":"null",
            "url":"about:blank","secureContext":true,"directParent":true,
            "parentOrigin":"https://example.com","ownerName":name,"ownerSrc":"about:blank",
            "ownerPolicy":SAME_ALLOW,"ownerSandboxed":false}),
        "native media iframe does not have the exact inherited document origin and owner",
    )
}

async fn retain(config: &Config, parent: Parent<'_>, proof: &Value) -> Result<()> {
    ensure(
        serde_json::to_vec(proof)?.len() <= 16 * 1024,
        "same-origin frame evidence exceeded its byte bound",
    )?;
    config
        .observe(parent.account, parent.phase, "network", proof)
        .await
}

pub(super) async fn create(
    cdp: &mut Cdp,
    config: &Config,
    parent: Parent<'_>,
    name: &str,
    main_frame: &str,
) -> Result<(String, u32, String)> {
    let session = parent.session;
    let expression = r#"(()=>{const frame=document.createElement('iframe');frame.name=__NAME__;
      frame.title='Dedicated private virtual media iframe';frame.src='about:blank';frame.allow=__ALLOW__;
      globalThis.__cmFingerprintVirtualMediaFrame=frame;document.body.append(frame);return true})()"#
        .replace("__NAME__", &serde_json::to_string(name)?).replace("__ALLOW__", &serde_json::to_string(SAME_ALLOW)?);
    ensure(
        cdp.evaluate(session, &expression).await? == true,
        "owned media iframe was not created",
    )?;
    let (frame, mut proof) = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let value = cdp
                .call("Page.getFrameTree", json!({}), Some(session))
                .await?;
            if let Some(frame) = node(&value["frameTree"], name, 0, &mut 128)? {
                let proof = json!({"step":"fingerprint_same_origin_frame_structure",
                    "main":value["frameTree"]["frame"],"child":frame,
                    "expectedParent":main_frame,"expectedName":name});
                if let Err(error) = validate_frame(
                    &value["frameTree"]["frame"],
                    frame,
                    parent.target,
                    name,
                    main_frame,
                ) {
                    retain(config, parent, &proof).await?;
                    return Err(error);
                }
                return Ok::<_, Box<dyn std::error::Error + Send + Sync>>((
                    frame["id"]
                        .as_str()
                        .filter(|value| !value.is_empty() && value.len() <= 128)
                        .ok_or("native media frame ID missing")?
                        .to_owned(),
                    proof,
                ));
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await??;
    let owner = cdp
        .call("DOM.getFrameOwner", json!({"frameId":frame}), Some(session))
        .await?;
    let backend = owner["backendNodeId"]
        .as_u64()
        .filter(|value| *value > 0)
        .ok_or("media iframe owner missing")?;
    let described = cdp
        .call(
            "DOM.describeNode",
            json!({"backendNodeId":backend}),
            Some(session),
        )
        .await?;
    ensure(
        described["node"]["backendNodeId"] == backend
            && described["node"]["frameId"] == frame
            && described["node"]["localName"] == "iframe",
        "native media frame owner mismatch",
    )?;
    let allow = frame_proof::allow_attribute(&described["node"])?;
    ensure(
        allow == SAME_ALLOW,
        "native same-origin media iframe policy mismatch",
    )?;
    let context = world(cdp, session, &frame).await?;
    let realm = cdp.call("Runtime.evaluate", json!({"contextId":context,
        "expression":r#"({origin:globalThis.origin,locationOrigin:location.origin,url:location.href,
            secureContext:isSecureContext,directParent:parent!==self&&parent===top,
            parentOrigin:parent.origin,ownerName:frameElement?.name,
            ownerSrc:frameElement?.getAttribute('src'),ownerPolicy:frameElement?.getAttribute('allow'),
            ownerSandboxed:frameElement?.hasAttribute('sandbox')})"#,
        "returnByValue":true}), Some(session)).await?;
    proof["owner"] = owner;
    proof["ownerNode"] = described;
    proof["realm"] = realm.clone();
    proof["executionContextId"] = context.into();
    retain(config, parent, &proof).await?;
    ensure(
        realm["exceptionDetails"].is_null(),
        "native media inherited origin could not be inspected",
    )?;
    validate_realm(&realm["result"]["value"], name)?;
    Ok((frame, context, allow))
}

pub(super) async fn remove(cdp: &mut Cdp, session: &str) -> Result<()> {
    ensure(cdp.evaluate(session, "(()=>{globalThis.__cmFingerprintVirtualMediaFrame?.remove();delete globalThis.__cmFingerprintVirtualMediaFrame;return true})()").await? == true,
        "private virtual media iframe cleanup failed")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_owned_media_frame_and_structural_limits_are_required() {
        let value =
            json!({"frame":{"id":"main"},"childFrames":[{"frame":{"id":"child","name":"owned"}}]});
        assert_eq!(
            node(&value, "owned", 0, &mut 128).unwrap().unwrap()["id"],
            "child"
        );
        assert!(node(&value, "other", 0, &mut 128).unwrap().is_none());
        assert!(node(&value, "owned", 17, &mut 128).is_err());
        assert!(node(&value, "owned", 0, &mut 0).is_err());
    }
    #[test]
    fn policies_grant_only_the_two_exact_fixture_origins() {
        assert!(SAME_ALLOW.contains("camera 'self'"));
        assert!(OOP_ALLOW.contains("camera https://example.org"));
        assert!(!OOP_ALLOW.contains('*') && !OOP_ALLOW.contains("claude"));
        assert!(
            frame_proof::allow_attribute(
                &json!({"attributes":["allow",OOP_ALLOW,"allow",SAME_ALLOW]})
            )
            .is_err()
        );
    }

    #[test]
    fn inherited_blank_origin_requires_both_native_parent_and_effective_realm() {
        let main = json!({"id":"main","securityOrigin":"https://example.com","secureContextType":"Secure"});
        let child = json!({"id":"child","name":"owned","parentId":"main","url":"about:blank",
            "securityOrigin":"://","secureContextType":"Secure"});
        validate_frame(&main, &child, "main", "owned", "main").unwrap();
        for (key, value) in [
            ("parentId", "other"),
            ("id", "main"),
            ("name", "other"),
            ("url", "https://example.org"),
            ("securityOrigin", "https://example.com"),
            ("secureContextType", "InsecureScheme"),
        ] {
            let mut wrong = child.clone();
            wrong[key] = value.into();
            assert!(validate_frame(&main, &wrong, "main", "owned", "main").is_err());
        }
        assert!(validate_frame(&main, &child, "other", "owned", "main").is_err());
        let realm = json!({"origin":"https://example.com","locationOrigin":"null",
            "url":"about:blank","secureContext":true,"directParent":true,
            "parentOrigin":"https://example.com","ownerName":"owned","ownerSrc":"about:blank",
            "ownerPolicy":SAME_ALLOW,"ownerSandboxed":false});
        validate_realm(&realm, "owned").unwrap();
        for key in [
            "origin",
            "parentOrigin",
            "ownerName",
            "ownerSrc",
            "ownerPolicy",
            "locationOrigin",
        ] {
            let mut wrong = realm.clone();
            wrong[key] = "other".into();
            assert!(validate_realm(&wrong, "owned").is_err());
        }
        for key in ["secureContext", "directParent", "ownerSandboxed"] {
            let mut wrong = realm.clone();
            wrong[key] = (!wrong[key].as_bool().unwrap()).into();
            assert!(validate_realm(&wrong, "owned").is_err());
        }
    }
}
