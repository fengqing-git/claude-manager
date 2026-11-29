//! Checks every reported document and realm against the settled baseline and the values
//! the account seed fixes. Pure: no browser is needed to test it.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::{Value, json};

use super::pages::Role;
use super::profile::Expected;

const SIGNATURE_FIELDS: [&str; 6] = ["hc", "dm", "canvas", "canvasExact", "canvasText", "fonts"];
const EXAMPLES: usize = 64;

/// What a document must be: its role, unique token, origin and child frames.
#[derive(Clone, Debug)]
pub(super) struct Expectation {
    pub(super) role: Role,
    pub(super) token: String,
    pub(super) origin: String,
    pub(super) frames: Vec<Expectation>,
}

/// The settled values per realm kind and document security.
#[derive(Debug, Default, Serialize)]
pub(super) struct Baseline {
    realms: BTreeMap<String, Value>,
}

fn key(kind: &str, secure: bool) -> String {
    format!("{kind}:{}", if secure { "secure" } else { "insecure" })
}

impl Baseline {
    pub(super) fn add(&mut self, secure: bool, realms: &Value) {
        for realm in realms.as_array().into_iter().flatten() {
            if let Some(kind) = realm["kind"].as_str() {
                self.realms.insert(key(kind, secure), realm.clone());
            }
        }
    }

    fn get(&self, kind: &str, secure: bool) -> Option<&Value> {
        self.realms.get(&key(kind, secure))
    }

    /// Problems that make the baseline itself unusable: a missing or failed realm, or a
    /// value the seed rules out.
    pub(super) fn problems(&self, expected: &Expected) -> Tally {
        let mut tally = Tally::default();
        let context = Context {
            baseline: self,
            expected,
        };
        for (secure, role) in [(false, Role::Top), (true, Role::Secure)] {
            for kind in role.realms() {
                let label = format!("baseline/{}", key(kind, secure));
                match self.get(kind, secure) {
                    None => tally.problem(json!({"kind":"missing_realm","at":label})),
                    Some(realm) => context.realm(realm, kind, secure, &label, &mut tally),
                }
            }
        }
        tally
    }
}

#[derive(Debug, Default, Serialize)]
pub(super) struct Tally {
    pub(super) documents: u64,
    pub(super) documents_by_role: BTreeMap<String, u64>,
    pub(super) realms: BTreeMap<String, u64>,
    pub(super) signatures_checked: u64,
    pub(super) early_laid_out: u64,
    pub(super) hidden_documents: u64,
    pub(super) web_fonts_loaded: u64,
    pub(super) web_fonts_not_loaded: u64,
    pub(super) webgl_unavailable: u64,
    pub(super) neutral_like: u64,
    pub(super) problems: u64,
    pub(super) examples: Vec<Value>,
}

impl Tally {
    fn problem(&mut self, detail: Value) {
        self.problems += 1;
        if self.examples.len() < EXAMPLES {
            self.examples.push(detail);
        }
    }

    pub(super) fn merge(&mut self, other: Tally) {
        self.documents += other.documents;
        for (role, count) in other.documents_by_role {
            *self.documents_by_role.entry(role).or_default() += count;
        }
        for (kind, count) in other.realms {
            *self.realms.entry(kind).or_default() += count;
        }
        self.signatures_checked += other.signatures_checked;
        self.early_laid_out += other.early_laid_out;
        self.hidden_documents += other.hidden_documents;
        self.web_fonts_loaded += other.web_fonts_loaded;
        self.web_fonts_not_loaded += other.web_fonts_not_loaded;
        self.webgl_unavailable += other.webgl_unavailable;
        self.neutral_like += other.neutral_like;
        self.problems += other.problems;
        let room = EXAMPLES.saturating_sub(self.examples.len());
        self.examples.extend(other.examples.into_iter().take(room));
    }

    /// Records one top-level report, or why none came back.
    pub(super) fn document(
        &mut self,
        report: Result<&Value, String>,
        expectation: &Expectation,
        baseline: &Baseline,
        expected: &Expected,
    ) {
        let context = Context { baseline, expected };
        match report {
            Ok(report) => context.document(report, expectation, &mut *self),
            Err(error) => {
                let mut missing = Vec::new();
                every_token(expectation, &mut missing);
                self.problem(json!({"kind":"report_failed","at":expectation.token,"error":error,"documents_lost":missing}));
            }
        }
    }
}

fn every_token(expectation: &Expectation, tokens: &mut Vec<String>) {
    tokens.push(expectation.token.clone());
    for frame in &expectation.frames {
        every_token(frame, tokens);
    }
}

struct Context<'a> {
    baseline: &'a Baseline,
    expected: &'a Expected,
}

impl Context<'_> {
    fn document(&self, report: &Value, expectation: &Expectation, tally: &mut Tally) {
        let at = expectation.token.as_str();
        if report["missing"] == true || !report.is_object() {
            tally.problem(json!({"kind":"missing_document","at":at,"src":report["src"]}));
            return;
        }
        tally.documents += 1;
        *tally
            .documents_by_role
            .entry(expectation.role.name().into())
            .or_default() += 1;
        let secure = expectation.role == Role::Secure;
        if report["role"] != expectation.role.name()
            || report["token"] != at
            || report["origin"] != expectation.origin.as_str()
            || report["secure"] != secure
        {
            tally.problem(
                json!({"kind":"wrong_document","at":at,"role":report["role"],
                "token":report["token"],"origin":report["origin"],"secure":report["secure"],
                "expected_origin":expectation.origin}),
            );
        }
        if report["visibility"] == "hidden" {
            tally.hidden_documents += 1;
        }
        let early = &report["early"];
        if early["laidOut"] == true {
            tally.early_laid_out += 1;
        } else {
            tally.problem(json!({"kind":"early_layout_missing","at":at,"early":early}));
        }
        if early["sig"].is_object() {
            self.signature(
                &early["sig"],
                "window",
                secure,
                &format!("{at}/early"),
                tally,
            );
        } else {
            tally.problem(json!({"kind":"early_sample_failed","at":at,"error":early["error"]}));
        }
        let realms = report["realms"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        for kind in expectation.role.realms() {
            match realms.iter().find(|realm| realm["kind"] == *kind) {
                None => tally.problem(json!({"kind":"missing_realm","at":format!("{at}/{kind}")})),
                Some(realm) => self.realm(realm, kind, secure, &format!("{at}/{kind}"), tally),
            }
        }
        for font in report["fonts"].as_array().into_iter().flatten() {
            if font == "loaded" {
                tally.web_fonts_loaded += 1;
            } else {
                tally.web_fonts_not_loaded += 1;
            }
        }
        let frames = report["frames"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        if frames.len() != expectation.frames.len() {
            tally.problem(json!({"kind":"frame_count","at":at,"reported":frames.len(),
                "expected":expectation.frames.len()}));
        }
        for (frame, expected) in frames.iter().zip(&expectation.frames) {
            self.document(frame, expected, tally);
        }
    }

    fn realm(&self, realm: &Value, kind: &str, secure: bool, at: &str, tally: &mut Tally) {
        *tally.realms.entry(kind.into()).or_default() += 1;
        if let Some(error) = realm.get("error") {
            tally.problem(json!({"kind":"realm_error","at":at,"error":error}));
            return;
        }
        match kind {
            "audio_worklet" if realm["exact"] != true => {
                tally.problem(json!({"kind":"perturbed_readback","at":at,"field":"exact"}));
            }
            "paint_worklet" if realm["loaded"] != true => {
                tally.problem(json!({"kind":"realm_error","at":at,"error":"not loaded"}));
            }
            "audio_worklet" | "paint_worklet" => {}
            _ => {
                self.signature(&realm["sig"], kind, secure, at, tally);
                if kind == "service" {
                    self.signature(&realm["late"], kind, secure, &format!("{at}/late"), tally);
                }
                if kind == "window" {
                    self.window(realm, secure, at, tally);
                }
            }
        }
    }

    fn window(&self, realm: &Value, secure: bool, at: &str, tally: &mut Tally) {
        let baseline = self.baseline.get("window", secure);
        if realm["audio"]["exact"] != true {
            tally.problem(json!({"kind":"perturbed_readback","at":at,"field":"audio.exact"}));
        }
        if let Some(baseline) = baseline {
            for field in ["audio", "layout"] {
                if realm[field] != baseline[field] {
                    tally.problem(json!({"kind":"differs_from_baseline","at":at,"field":field,
                        "observed":realm[field],"baseline":baseline[field]}));
                }
            }
        }
        // WebGL readback exactness is GPU-sensitive, so it is compared to the baseline (a
        // correctly configured v2 renderer) rather than asserted bit-exact. The GPU vendor
        // and renderer strings must match the baseline: the neutral v1 profile aliases them.
        let webgl = &realm["webgl"];
        let reference = baseline.map(|baseline| &baseline["webgl"]);
        if !webgl["renderer"].is_string() {
            if reference.is_some_and(|reference| reference["renderer"].is_string()) {
                tally.webgl_unavailable += 1;
            }
            return;
        }
        if let Some(reference) = reference.filter(|reference| reference["renderer"].is_string()) {
            for field in ["vendor", "renderer", "exact"] {
                if webgl[field] != reference[field] {
                    tally.problem(json!({"kind":"differs_from_baseline","at":at,"field":format!("webgl.{field}"),
                        "observed":webgl[field],"baseline":reference[field]}));
                }
            }
        }
    }

    fn signature(&self, sig: &Value, kind: &str, secure: bool, at: &str, tally: &mut Tally) {
        tally.signatures_checked += 1;
        if !sig.is_object() {
            tally.problem(json!({"kind":"missing_signature","at":at}));
            return;
        }
        let expected = self.expected;
        let hc = sig["hc"].as_u64();
        let neutral = hc == Some(u64::from(expected.neutral_hardware_concurrency))
            && expected.concurrency_tells_neutral_apart;
        if hc != Some(u64::from(expected.hardware_concurrency)) {
            tally.problem(
                json!({"kind":"seed_mismatch","at":at,"field":"hc","observed":sig["hc"],
                "expected":expected.hardware_concurrency,"neutral":neutral}),
            );
        }
        let memory_ok = match (secure, sig["dm"].as_f64()) {
            (true, Some(value)) => expected.accepts_memory(value),
            (false, None) => sig["dm"].is_null(),
            _ => false,
        };
        if !memory_ok {
            tally.problem(
                json!({"kind":"seed_mismatch","at":at,"field":"dm","observed":sig["dm"],
                "expected":if secure { json!(expected.device_memory) } else { Value::Null }}),
            );
        }
        let canvas = sig["canvas"] != "unavailable";
        if canvas && sig["canvasExact"] != true {
            tally.problem(json!({"kind":"perturbed_readback","at":at,"field":"canvasExact"}));
        }
        if neutral || (canvas && sig["canvasExact"] == false) {
            tally.neutral_like += 1;
        }
        let Some(baseline) = self.baseline.get(kind, secure).map(|realm| &realm["sig"]) else {
            tally.problem(json!({"kind":"no_baseline","at":at}));
            return;
        };
        let differing: Vec<_> = SIGNATURE_FIELDS
            .iter()
            .filter(|field| sig[**field] != baseline[**field])
            .map(|field| json!({"field":field,"observed":sig[*field],"baseline":baseline[*field]}))
            .collect();
        if !differing.is_empty() {
            tally.problem(json!({"kind":"differs_from_baseline","at":at,"fields":differing}));
        }
    }
}

#[cfg(test)]
#[path = "devtools_acceptance_renderer_stress_verify_tests.rs"]
mod tests;
