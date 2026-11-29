use std::io;

use serde_json::{Value, json};

use super::{Config, Participant, Result, ensure, mcp};

impl Participant {
    pub(in super::super) async fn script_with_denials(
        &mut self,
        config: &Config,
        body: &str,
        expected: &[super::super::request_events::Expected],
    ) -> Result<Value> {
        let id = self.next;
        self.next = self
            .next
            .checked_add(super::super::request_events::RESERVED_IDS)
            .ok_or_else(|| io::Error::other("fixture request IDs exhausted"))?;
        let marker = format!("PASS:foreign-web-requests:{}", self.nonce);
        let function = format!(
            "async()=>{{{body};return {};}}",
            serde_json::to_string(&marker)?
        );
        let client = self
            .client
            .as_mut()
            .ok_or_else(|| io::Error::other("the fixture Node already closed"))?;
        let step = format!("{}-foreign-web-requests", self.label);
        let (response, events) = tokio::join!(
            mcp::tool(
                client,
                config,
                &step,
                "evaluate_script",
                json!({"pageId":self.page,"function":function,"waitForStableDom":false})
            ),
            super::super::request_events::collect(
                &mut self.control,
                config,
                &self.label,
                id,
                &self.session,
                expected
            )
        );
        if events.is_err() {
            let diagnostic_step = format!("{}-mcp-network-on-denial-failure", self.label);
            let diagnostic = mcp::tool(
                client,
                config,
                &diagnostic_step,
                "list_network_requests",
                json!({"pageId":self.page,"pageSize":64,"includePreservedRequests":false}),
            )
            .await;
            config.write_json(
                &format!("{diagnostic_step}-status.json"),
                &json!({"v":1,"diagnostic_only":true,"tool_succeeded":diagnostic.is_ok(),
                    "original_denial_collection_failed":true}),
            )?;
        }
        let response = response?;
        ensure(
            mcp::text(&response).contains(&marker),
            "the foreign request script did not complete its assertions",
        )?;
        events
    }
}
