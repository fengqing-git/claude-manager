use super::super::super::runtime_cdp::Cdp;
use super::super::Result;
use super::super::protocol::ensure;
use base64::Engine;
use serde_json::{Value, json};
use std::io;
use std::time::Duration;

pub(super) const STATE: &str = "globalThis.__cmFingerprintNative";

#[cfg(test)]
#[path = "acceptance_test_fingerprint_fetch_tests.rs"]
mod scope_tests;

pub(super) struct Rule {
    pub(super) url: String,
    pub(super) mime: &'static str,
    pub(super) body: Vec<u8>,
    pub(super) limit: usize,
    pub(super) count: usize,
}

impl Rule {
    pub(super) fn new(url: String, mime: &'static str, body: Vec<u8>, limit: usize) -> Self {
        Self {
            url,
            mime,
            body,
            limit,
            count: 0,
        }
    }

    fn accepts(&self, request: &Value) -> bool {
        request["url"] == self.url
            && request["method"] == "GET"
            && request["hasPostData"].as_bool() != Some(true)
            && self.count < self.limit
    }

    fn exact_pattern(&self) -> String {
        let mut pattern = String::with_capacity(self.url.len() + 4);
        for character in self.url.chars() {
            if matches!(character, '\\' | '*' | '?') {
                pattern.push('\\');
            }
            pattern.push(character);
        }
        pattern
    }
}

pub(super) struct Interceptor {
    pub(super) rules: Vec<Rule>,
}

impl Interceptor {
    pub(super) async fn enable(&self, cdp: &mut Cdp, main_session: &str) -> Result<()> {
        ensure(
            !self.rules.is_empty()
                && self.rules.len() <= 5
                && !main_session.is_empty()
                && main_session.len() <= 128,
            "bounded exact fingerprint fixtures required",
        )?;
        let patterns = json!({"patterns":self.rules.iter().map(|rule|
            json!({"urlPattern":rule.exact_pattern(),"requestStage":"Request"})).collect::<Vec<_>>()});
        if let Err(error) = cdp.call("Fetch.enable", patterns.clone(), None).await {
            let _ = disable(cdp, main_session).await;
            return Err(error.into());
        }
        // Browser Fetch does not refresh an already-loaded page's factories.
        if let Err(error) = cdp.call("Fetch.enable", patterns, Some(main_session)).await {
            let _ = disable(cdp, main_session).await;
            return Err(error.into());
        }
        Ok(())
    }

    pub(super) fn diagnostics(&self) -> Value {
        json!({"version":1,"intendedScopes":["browser","existing_main_target"],
            "exactGetOnly":true,"rules":self.rules.iter().map(|rule| json!({
                "resource":match rule.mime {"font/woff"=>"owned_font","application/javascript"=>"owned_worker_script",
                    "image/png"=>"owned_canvas_taint_image",_=>"owned_oop_document"},
                "fulfillCount":rule.count,"limit":rule.limit,
                "fulfillResponseCode":if rule.count > 0 {Some(200)} else {None},
                "responseCodeSource":"successful_Fetch.fulfillRequest"})).collect::<Vec<_>>()})
    }

    pub(super) async fn drain(&mut self, cdp: &mut Cdp) -> Result<()> {
        while let Some(event) = cdp.take_event("Fetch.requestPaused") {
            let request = &event["params"]["request"];
            let rule = self
                .rules
                .iter_mut()
                .find(|rule| rule.accepts(request))
                .ok_or("unexpected or repeated fingerprint fixture interception")?;
            let request_id = event["params"]["requestId"]
                .as_str()
                .filter(|value| !value.is_empty() && value.len() <= 256)
                .ok_or("invalid fingerprint fixture request ID")?;
            let session = event["sessionId"].as_str();
            cdp.call(
                "Fetch.fulfillRequest",
                json!({"requestId":request_id,"responseCode":200,
                "responseHeaders":[{"name":"Content-Type","value":rule.mime},
                {"name":"Cache-Control","value":"no-store, max-age=0"},
                {"name":"Content-Length","value":rule.body.len().to_string()},
                {"name":"X-Content-Type-Options","value":"nosniff"}],
                "body":base64::engine::general_purpose::STANDARD.encode(&rule.body)}),
                session,
            )
            .await?;
            rule.count += 1;
        }
        Ok(())
    }

    pub(super) fn count(&self, url: &str) -> usize {
        self.rules
            .iter()
            .find(|rule| rule.url == url)
            .map_or(0, |rule| rule.count)
    }

    pub(super) async fn poll(&mut self, cdp: &mut Cdp, session: &str) -> Result<Value> {
        tokio::time::timeout(Duration::from_secs(90), async {
            loop {
                self.drain(cdp).await?;
                let state = cdp.evaluate(session, STATE).await?;
                self.drain(cdp).await?;
                match state["state"].as_str() {
                    Some("done") => return Ok(state["value"].clone()),
                    Some("failed") => {
                        return Err(io::Error::other(
                            "native fingerprint JavaScript observation failed",
                        )
                        .into());
                    }
                    Some("pending") => tokio::time::sleep(Duration::from_millis(50)).await,
                    _ => {
                        return Err(io::Error::other(
                            "native fingerprint pending state disappeared",
                        )
                        .into());
                    }
                }
            }
        })
        .await?
    }
}

pub(super) async fn disable(cdp: &mut Cdp, main_session: &str) -> Result<()> {
    let browser = cdp.call("Fetch.disable", json!({}), None).await;
    // Refresh the page only after Browser Fetch has also been removed.
    let page = cdp
        .call("Fetch.disable", json!({}), Some(main_session))
        .await;
    browser?;
    page?;
    Ok(())
}

pub(super) async fn begin(cdp: &mut Cdp, session: &str, expression: &str) -> Result<()> {
    let expression = format!(
        r#"(()=>{{{STATE}={{state:'pending'}};
        Promise.resolve().then(()=>({expression})).then(value=>{{{STATE}={{state:'done',value}}}},
            error=>{{{STATE}={{state:'failed',error:String(error?.name||'Error').slice(0,80)}}}});
        return true;}})()"#
    );
    let value = cdp
        .call(
            "Runtime.evaluate",
            json!({"expression":expression,"awaitPromise":false,
        "returnByValue":true,"userGesture":true}),
            Some(session),
        )
        .await?;
    ensure(
        value["exceptionDetails"].is_null() && value["result"]["value"] == true,
        "native fingerprint asynchronous observation did not start",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interception_is_exact_get_only_and_bounded() {
        let mut rule = Rule::new(
            "https://example.com/__cm_fingerprint/owned/font.woff".into(),
            "font/woff",
            vec![0],
            1,
        );
        let request = json!({"url":rule.url,"method":"GET"});
        assert!(rule.accepts(&request));
        assert!(!rule.accepts(&json!({"url":format!("{}?extra=1",rule.url),"method":"GET"})));
        assert!(!rule.accepts(&json!({"url":rule.url,"method":"POST"})));
        assert!(!rule.accepts(&json!({"url":rule.url,"method":"GET","hasPostData":true})));
        rule.count = 1;
        assert!(!rule.accepts(&request));
    }

    #[test]
    fn escapes_query_and_wildcards_in_devtools_patterns() {
        let rule = Rule::new(
            "https://example.org/?cm_fingerprint=owned*?".into(),
            "text/html",
            vec![0],
            1,
        );
        assert_eq!(
            rule.exact_pattern(),
            "https://example.org/\\?cm_fingerprint=owned\\*\\?"
        );
    }

    #[test]
    fn diagnostics_record_fulfill_status_without_urls_scripts_or_identity() {
        let rule = Rule::new(
            "https://example.com/private-fixture".into(),
            "font/woff",
            b"private-script-or-font".to_vec(),
            1,
        );
        let mut interceptor = Interceptor { rules: vec![rule] };
        assert!(interceptor.diagnostics()["rules"][0]["fulfillResponseCode"].is_null());
        interceptor.rules[0].count = 1;
        let value = interceptor.diagnostics();
        assert_eq!(value["rules"][0]["fulfillResponseCode"], 200);
        assert_eq!(value["rules"][0]["fulfillCount"], 1);
        let text = value.to_string();
        assert!(!text.contains("private-fixture") && !text.contains("private-script-or-font"));
    }
}
