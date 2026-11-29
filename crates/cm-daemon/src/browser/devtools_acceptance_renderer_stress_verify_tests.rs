use super::*;

const PUBLIC: &str = "http://93.184.216.34:4000";
const SECURE: &str = "http://host.cm.localhost:5000";

fn expected() -> Expected {
    Expected {
        hardware_concurrency: 8,
        neutral_hardware_concurrency: 12,
        device_memory: vec![8.0, 8.0, 8.0],
        native_device_memory: vec![8.0, 32.0, 64.0],
        concurrency_tells_neutral_apart: true,
        memory_tells_neutral_apart: true,
    }
}

fn sig(secure: bool) -> Value {
    json!({"hc":8,"dm":if secure { json!(8) } else { Value::Null },"canvasExact":true,
        "canvasText":"00aa","fonts":"11bb"})
}

fn realms(secure: bool) -> Value {
    let worker = |kind: &str| json!({"kind":kind,"secure":secure,"sig":sig(secure)});
    let mut realms = vec![
        json!({"kind":"window","secure":secure,"sig":sig(secure),
            "audio":{"exact":true,"hash":"cafe"},"webgl":{"vendor":"V","renderer":"R","exact":true},
            "layout":[640,512]}),
        worker("dedicated"),
        worker("shared"),
    ];
    if secure {
        realms.push(json!({"kind":"service","secure":true,"sig":sig(true),"late":sig(true)}));
        realms.push(json!({"kind":"audio_worklet","exact":true}));
        realms.push(json!({"kind":"paint_worklet","loaded":true}));
    }
    Value::Array(realms)
}

fn baseline() -> Baseline {
    let mut baseline = Baseline::default();
    baseline.add(false, &realms(false));
    baseline.add(true, &realms(true));
    baseline
}

fn report(role: Role, token: &str, origin: &str, frames: Vec<Value>) -> Value {
    let secure = role == Role::Secure;
    json!({"role":role.name(),"token":token,"origin":origin,"secure":secure,"visibility":"hidden",
        "early":{"sig":sig(secure),"laidOut":true},"realms":realms(secure),
        "fonts":["loaded","loaded"],"frames":frames})
}

fn frame_report(token: &str) -> Value {
    let mut frame = report(Role::Frame, token, PUBLIC, Vec::new());
    frame["realms"]
        .as_array_mut()
        .unwrap()
        .retain(|realm| realm["kind"] != "shared");
    frame
}

fn expectation(role: Role, token: &str, origin: &str, frames: Vec<Expectation>) -> Expectation {
    Expectation {
        role,
        token: token.into(),
        origin: origin.into(),
        frames,
    }
}

fn secure_page() -> (Value, Expectation) {
    let report = report(Role::Secure, "w1-s", SECURE, vec![frame_report("w1-s.f0")]);
    let frame = expectation(Role::Frame, "w1-s.f0", PUBLIC, Vec::new());
    (
        report,
        expectation(Role::Secure, "w1-s", SECURE, vec![frame]),
    )
}

fn check(report: &Value, expectation: &Expectation) -> Tally {
    let mut tally = Tally::default();
    tally.document(Ok(report), expectation, &baseline(), &expected());
    tally
}

#[test]
fn a_configured_baseline_and_matching_documents_pass() {
    assert_eq!(baseline().problems(&expected()).problems, 0);
    let (report, expectation) = secure_page();
    let tally = check(&report, &expectation);
    assert_eq!(tally.problems, 0, "{:?}", tally.examples);
    assert_eq!(tally.documents, 2);
    assert_eq!(tally.realms["service"], 1);
    assert_eq!(tally.realms["window"], 2);
    assert_eq!(tally.signatures_checked, 6 + 3);
    assert_eq!((tally.early_laid_out, tally.web_fonts_loaded), (2, 4));
}

#[test]
fn a_neutral_worker_is_reported_against_the_seed_and_the_baseline() {
    let (mut report, expectation) = secure_page();
    let worker = &mut report["frames"][0]["realms"][1]["sig"];
    worker["hc"] = json!(12);
    worker["canvasExact"] = json!(false);
    worker["canvasText"] = json!("ffff");
    let tally = check(&report, &expectation);
    let kinds: Vec<_> = tally
        .examples
        .iter()
        .map(|problem| problem["kind"].clone())
        .collect();
    assert_eq!(
        kinds,
        [
            "seed_mismatch",
            "perturbed_readback",
            "differs_from_baseline"
        ]
    );
    assert_eq!(tally.examples[0]["neutral"], true);
    assert_eq!(tally.examples[0]["at"], "w1-s.f0/dedicated");
    assert_eq!(tally.neutral_like, 1);
    assert_eq!(tally.examples[2]["fields"].as_array().unwrap().len(), 3);
}

#[test]
fn device_memory_is_secure_only_and_seed_bound() {
    let (mut report, expectation) = secure_page();
    report["realms"][3]["late"]["dm"] = json!(64);
    report["frames"][0]["early"]["sig"]["dm"] = json!(8);
    let tally = check(&report, &expectation);
    let at: Vec<_> = tally
        .examples
        .iter()
        .filter(|problem| problem["field"] == "dm")
        .map(|problem| problem["at"].clone())
        .collect();
    assert_eq!(at, ["w1-s/service/late", "w1-s.f0/early"].map(Value::from));
}

#[test]
fn missing_frames_realms_and_failed_reports_count_as_problems() {
    let (mut report, expectation) = secure_page();
    report["frames"][0] = json!({"missing":true,"src":"http://93.184.216.35:4000/x"});
    report["realms"]
        .as_array_mut()
        .unwrap()
        .retain(|realm| realm["kind"] != "paint_worklet");
    report["realms"][1] = json!({"kind":"dedicated","error":"dedicated worker failed"});
    let tally = check(&report, &expectation);
    let kinds: Vec<_> = tally
        .examples
        .iter()
        .map(|problem| problem["kind"].clone())
        .collect();
    assert_eq!(kinds, ["realm_error", "missing_realm", "missing_document"]);
    let mut lost = Tally::default();
    lost.document(
        Err("timed out".into()),
        &expectation,
        &baseline(),
        &expected(),
    );
    assert_eq!(
        lost.examples[0]["documents_lost"],
        json!(["w1-s", "w1-s.f0"])
    );
    assert_eq!(lost.documents, 0);
}

#[test]
fn unavailable_webgl_is_counted_but_a_changed_renderer_is_not_accepted() {
    let page = expectation(Role::Popup, "w1-p0", PUBLIC, Vec::new());
    let mut report = report(Role::Popup, "w1-p0", PUBLIC, Vec::new());
    report["realms"][0]["webgl"] = Value::Null;
    let tally = check(&report, &page);
    assert_eq!((tally.problems, tally.webgl_unavailable), (0, 1));
    report["realms"][0]["webgl"] = json!({"vendor":"V","renderer":"alias","exact":false});
    let tally = check(&report, &page);
    let fields: Vec<_> = tally
        .examples
        .iter()
        .map(|problem| problem["field"].clone())
        .collect();
    assert_eq!(fields, ["webgl.renderer", "webgl.exact"].map(Value::from));
}

#[test]
fn a_document_from_the_wrong_origin_or_role_is_rejected() {
    let page = expectation(Role::Top, "w1-t0", PUBLIC, Vec::new());
    let mut report = report(Role::Top, "w1-t0", "http://93.184.216.35:4000", Vec::new());
    report["early"]["laidOut"] = json!(false);
    let tally = check(&report, &page);
    let kinds: Vec<_> = tally
        .examples
        .iter()
        .map(|problem| problem["kind"].clone())
        .collect();
    assert_eq!(kinds, ["wrong_document", "early_layout_missing"]);
}

#[test]
fn merging_keeps_counts_and_bounds_examples() {
    let mut total = Tally::default();
    for _ in 0..3 {
        let mut part = Tally::default();
        for index in 0..30 {
            part.problem(json!({"index":index}));
        }
        part.documents = 2;
        part.realms.insert("window".into(), 2);
        total.merge(part);
    }
    assert_eq!((total.problems, total.documents), (90, 6));
    assert_eq!(total.realms["window"], 6);
    assert_eq!(total.examples.len(), EXAMPLES);
}
