use super::super::super::runtime_cdp::Cdp;
use super::super::Result;
use super::super::protocol::{Config, ensure};
use super::assets::sha256;
use cm_model::InstanceId;
use serde_json::{Value, json};

const MAX_RAW_BYTES: usize = 256 * 1024;

#[derive(Clone, Copy)]
pub(super) struct Parent<'a> {
    pub(super) account: InstanceId,
    pub(super) phase: u8,
    pub(super) session: &'a str,
    pub(super) target: &'a str,
}

pub(super) struct Link {
    pub(super) main_frame: String,
    pub(super) child_frame: String,
    pub(super) allow: String,
}

pub(super) fn allow_attribute(node: &Value) -> Result<String> {
    let attributes = node["attributes"]
        .as_array()
        .filter(|values| values.len() <= 128 && values.len().is_multiple_of(2))
        .ok_or("bounded native frame policy attributes required")?;
    let policies: Vec<_> = attributes
        .as_chunks::<2>()
        .0
        .iter()
        .filter(|pair| pair[0] == "allow")
        .collect();
    ensure(policies.len() <= 1, "duplicate native iframe policy")?;
    policies.first().map_or(Ok(String::new()), |pair| {
        Ok(pair[1]
            .as_str()
            .filter(|value| value.len() <= 256)
            .ok_or("bounded native iframe policy required")?
            .to_owned())
    })
}

struct Snapshot<'a> {
    main: &'a Value,
    child: &'a Value,
    target: &'a Value,
    owner: &'a Value,
    node: &'a Value,
}

fn frame_id(tree: &Value) -> Result<&str> {
    tree["frameTree"]["frame"]["id"]
        .as_str()
        .filter(|value| !value.is_empty() && value.len() <= 128)
        .ok_or_else(|| "native OOP frame identity missing or excessive".into())
}

fn local_contains(tree: &Value, id: &str, depth: usize, remaining: &mut usize) -> Result<bool> {
    ensure(
        depth <= 16 && *remaining > 0,
        "native local frame tree exceeded its structural bound",
    )?;
    *remaining -= 1;
    ensure(
        tree["frame"]["id"].is_string(),
        "native local frame tree identity missing",
    )?;
    if tree["frame"]["id"] == id {
        return Ok(true);
    }
    let Some(children) = tree.get("childFrames").filter(|value| !value.is_null()) else {
        return Ok(false);
    };
    let children = children
        .as_array()
        .ok_or("native child frame tree must be an array")?;
    for child in children {
        if local_contains(child, id, depth + 1, remaining)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn validate(
    snapshot: Snapshot<'_>,
    main_target: &str,
    child_target: &str,
    url: &str,
) -> Result<Link> {
    let main = &snapshot.main["frameTree"]["frame"];
    let child = &snapshot.child["frameTree"]["frame"];
    let main_frame = frame_id(snapshot.main)?;
    let child_frame = frame_id(snapshot.child)?;
    let target = &snapshot.target["targetInfo"];
    ensure(
        main["securityOrigin"] == "https://example.com" && main_frame == main_target,
        "OOP main frame does not match the native example.com page target",
    )?;
    ensure(
        child["securityOrigin"] == "https://example.org" && child["url"] == url,
        "OOP child frame has the wrong exact URL or security origin",
    )?;
    ensure(
        main_frame != child_frame && child_frame == child_target && child["parentId"] == main_frame,
        "OOP child root parentId or native target/frame token does not match the main frame",
    )?;
    ensure(
        target["targetId"] == child_target
            && target["type"] == "iframe"
            && target["url"] == url
            && target["attached"] == true
            && target["parentId"] == main_target
            && target["parentFrameId"] == main_frame,
        "OOP native iframe target does not identify the exact attached parent page and frame",
    )?;
    // Page.getFrameTree deliberately omits RemoteFrame children from the parent renderer.
    ensure(
        !local_contains(&snapshot.main["frameTree"], child_frame, 0, &mut 128)?,
        "OOP child appeared as a LocalFrame in the main renderer",
    )?;
    let backend = snapshot.owner["backendNodeId"]
        .as_u64()
        .filter(|value| *value > 0)
        .ok_or("native OOP owner backend node identity missing")?;
    let node = &snapshot.node["node"];
    let attributes = node["attributes"]
        .as_array()
        .filter(|values| values.len() <= 128 && values.len().is_multiple_of(2))
        .ok_or("bounded native iframe owner attributes missing")?;
    let sources: Vec<_> = attributes
        .as_chunks::<2>()
        .0
        .iter()
        .filter(|pair| pair[0] == "src")
        .collect();
    ensure(
        node["backendNodeId"] == backend
            && node["localName"] == "iframe"
            && node["frameId"] == child_frame
            && sources.len() == 1
            && sources[0][1] == url,
        "native DOM frame owner does not map the exact fixture iframe to the OOP frame",
    )?;
    Ok(Link {
        main_frame: main_frame.to_owned(),
        child_frame: child_frame.to_owned(),
        allow: allow_attribute(node)?,
    })
}

async fn retain(
    config: &Config,
    parent: Parent<'_>,
    stage: &str,
    part: &str,
    raw: Value,
) -> Result<()> {
    let bytes = serde_json::to_vec(&raw)?;
    let bounded = bytes.len() <= MAX_RAW_BYTES;
    let value = if bounded {
        json!({"step":"fingerprint_oop_frame_structure","stage":stage,"part":part,"raw":raw})
    } else {
        json!({"step":"fingerprint_oop_frame_structure","stage":stage,"part":part,
            "rawOmittedBecauseOversize":true,"rawBytes":bytes.len(),"rawSha256":sha256(&bytes)})
    };
    config
        .observe(parent.account, parent.phase, "network", &value)
        .await?;
    ensure(bounded, "native OOP raw evidence exceeded its byte bound")
}

pub(super) async fn verify(
    cdp: &mut Cdp,
    config: &Config,
    parent: Parent<'_>,
    child_session: &str,
    child_target: &str,
    url: &str,
    stage: &str,
) -> Result<Link> {
    let child = cdp
        .call("Page.getFrameTree", json!({}), Some(child_session))
        .await?;
    let main = cdp
        .call("Page.getFrameTree", json!({}), Some(parent.session))
        .await?;
    retain(
        config,
        parent,
        stage,
        "frame_trees",
        json!({"main":main,"child":child,
        "mainTargetId":parent.target,"childTargetId":child_target,"expectedChildUrl":url}),
    )
    .await?;
    let target = cdp
        .call(
            "Target.getTargetInfo",
            json!({"targetId":child_target}),
            None,
        )
        .await?;
    retain(config, parent, stage, "target_info", target.clone()).await?;
    let owner = cdp
        .call(
            "DOM.getFrameOwner",
            json!({"frameId":frame_id(&child)?}),
            Some(parent.session),
        )
        .await?;
    let backend = owner["backendNodeId"]
        .as_u64()
        .filter(|value| *value > 0)
        .ok_or("native OOP owner backend node missing")?;
    let node = cdp
        .call(
            "DOM.describeNode",
            json!({"backendNodeId":backend,"depth":0,"pierce":false}),
            Some(parent.session),
        )
        .await?;
    retain(
        config,
        parent,
        stage,
        "frame_owner",
        json!({"owner":owner,"node":node}),
    )
    .await?;
    validate(
        Snapshot {
            main: &main,
            child: &child,
            target: &target,
            owner: &owner,
            node: &node,
        },
        parent.target,
        child_target,
        url,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values() -> (Value, Value, Value, Value, Value) {
        let url = "https://example.org/?cm_fingerprint=owned";
        (
            json!({"frameTree":{"frame":{"id":"main","securityOrigin":"https://example.com"}}}),
            json!({"frameTree":{"frame":{"id":"child","parentId":"main","url":url,"securityOrigin":"https://example.org"}}}),
            json!({"targetInfo":{"targetId":"child","type":"iframe","url":url,"attached":true,"parentId":"main","parentFrameId":"main"}}),
            json!({"backendNodeId":42}),
            json!({"node":{"backendNodeId":42,"localName":"iframe","frameId":"child","attributes":["src",url]}}),
        )
    }

    fn check(values: &(Value, Value, Value, Value, Value)) -> Result<Link> {
        validate(
            Snapshot {
                main: &values.0,
                child: &values.1,
                target: &values.2,
                owner: &values.3,
                node: &values.4,
            },
            "main",
            "child",
            "https://example.org/?cm_fingerprint=owned",
        )
    }

    #[test]
    fn remote_root_parent_id_links_trees_without_a_local_child_entry() {
        let link = check(&values()).unwrap();
        assert_eq!(link.main_frame, "main");
        assert_eq!(link.child_frame, "child");
    }

    #[test]
    fn rejects_local_frame_even_with_matching_url_and_parent() {
        let mut data = values();
        data.0["frameTree"]["childFrames"] = json!([data.1["frameTree"].clone()]);
        assert!(check(&data).is_err());
    }

    #[test]
    fn rejects_confused_target_frame_and_parent_identities() {
        for key in ["id", "parentId"] {
            let mut data = values();
            data.1["frameTree"]["frame"][key] = json!("other");
            assert!(check(&data).is_err());
        }
        for key in ["targetId", "parentId", "parentFrameId", "type"] {
            let mut data = values();
            data.2["targetInfo"][key] = json!("other");
            assert!(check(&data).is_err());
        }
    }

    #[test]
    fn rejects_wrong_native_owner_url_origin_and_backend_identity() {
        for key in ["frameId", "localName", "backendNodeId"] {
            let mut data = values();
            data.4["node"][key] = json!("other");
            assert!(check(&data).is_err());
        }
        let mut data = values();
        data.4["node"]["attributes"] = json!(["src", "https://example.org/other"]);
        assert!(check(&data).is_err());
        data = values();
        data.1["frameTree"]["frame"]["securityOrigin"] = json!("https://example.com");
        assert!(check(&data).is_err());
    }

    #[test]
    fn local_tree_scan_is_structurally_bounded() {
        let mut budget = 0;
        assert!(local_contains(&values().0["frameTree"], "child", 0, &mut budget).is_err());
        assert!(local_contains(&values().0["frameTree"], "child", 17, &mut 128).is_err());
    }
}
