use super::*;

fn fixture() -> (Documents, BTreeMap<String, String>, BTreeMap<String, u8>) {
    let url = "http://host.cm.localhost:32145/cm-local-owned/frame";
    let mut documents = Documents::new(&[Expected {
        kind: Kind::Iframe,
        url: url.into(),
    }]);
    let children = BTreeMap::from([("child".into(), "frame".into())]);
    documents
        .observe(
            &json!({"sessionId":"parent","method":"Page.frameAttached",
        "params":{"frameId":"frame","parentFrameId":"main"}}),
            "parent",
            &children,
        )
        .unwrap();
    documents
        .observe(
            &json!({"sessionId":"parent","method":"Page.frameRequestedNavigation",
        "params":{"frameId":"frame","url":url,"reason":"initialFrameNavigation"}}),
            "parent",
            &children,
        )
        .unwrap();
    (documents, children, BTreeMap::from([("child".into(), 3)]))
}

fn snapshot() -> Value {
    json!({"captured":true,"failure":null,"frame_tree":{"frame":{
        "id":"frame","parentId":"main","loaderId":"new-loader",
        "url":"chrome-error://chromewebdata/",
        "unreachableUrl":"http://host.cm.localhost:32145/cm-local-owned/frame"}}})
}

#[test]
fn an_exact_error_document_proves_only_its_bound_frame_attempt() {
    let (documents, children, enabled) = fixture();
    let target = documents.targets(&children, &enabled).unwrap().remove(0);
    let proof = target.verify(&snapshot()).unwrap();
    assert_eq!(proof["evidence"], "frame_error_document");
    assert_eq!(proof["stopped_observed"], false);
    assert!(proof.get("request_id").is_none() && proof.get("error").is_none());
}

#[test]
fn pending_foreign_or_incomplete_documents_never_pass() {
    let (documents, children, enabled) = fixture();
    let target = documents.targets(&children, &enabled).unwrap().remove(0);
    for (field, value) in [
        ("id", json!("foreign")),
        ("parentId", json!("foreign")),
        ("loaderId", json!("")),
        ("url", json!("about:blank")),
        (
            "unreachableUrl",
            json!("http://host.cm.localhost:32145/cm-local-other/frame"),
        ),
    ] {
        let mut data = snapshot();
        data["frame_tree"]["frame"][field] = value;
        assert!(target.verify(&data).is_err(), "{field}");
    }
    let mut data = snapshot();
    data["captured"] = false.into();
    assert!(target.verify(&data).is_err());
}

#[test]
fn correct_parent_reason_and_both_domain_acks_are_required() {
    let (mut documents, children, mut enabled) = fixture();
    enabled.insert("child".into(), 1);
    assert!(documents.targets(&children, &enabled).is_none());
    enabled.insert("child".into(), 3);
    documents.requests.values_mut().next().unwrap().1 = "scriptInitiated".into();
    assert!(documents.targets(&children, &enabled).is_none());
    documents.requests.values_mut().next().unwrap().1 = "initialFrameNavigation".into();
    documents.parents.clear();
    assert!(documents.targets(&children, &enabled).is_none());
}
