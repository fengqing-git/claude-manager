#[path = "devtools_acceptance_local_driver_denials.rs"]
mod denials;
#[path = "devtools_acceptance_local_driver_wire.rs"]
mod wire;

use wire::{command, command_bounded, command_message, target_ids};
#[cfg(test)]
use wire::{observation_url, summarize_packet};

use std::io;
use std::time::Duration;

use cm_model::InstanceId;
use serde_json::{Value, json};

use super::{Config, Fixture, Result, ensure, mcp};
use super::{cleanup, resources};
use crate::browser::devtools::Connection;
use crate::browser::runtime::Launch;
use crate::mcp::FixtureMcp;

pub(super) struct Participant {
    pub(super) id: InstanceId,
    pub(super) nonce: String,
    pub(super) target: String,
    pub(super) page: u64,
    pub(super) label: String,
    pub(super) browser: Fixture,
    client: Option<FixtureMcp>,
    control: Connection,
    session: String,
    next: u32,
}

impl Participant {
    pub(super) async fn launch(
        config: &Config,
        label: &str,
        nonce: String,
        launch: Launch,
    ) -> Result<Self> {
        let id = launch.instance.id;
        let mut browser = Fixture::launch(config, launch).await?;
        let mut client = None;
        let opening = cleanup::protected("participant opening", None, async {
            let hub = browser.hub()?;
            let mut control = hub.connect().await?;
            let before = command(
                &mut control,
                config,
                &format!("{label}-targets-before"),
                1,
                "Target.getTargets",
                json!({}),
                None,
            )
            .await?;
            let previous = target_ids(&before)?;
            client = Some(
                FixtureMcp::spawn(&config.runtime, &config.output.join("instances"), id, hub)
                    .await?,
            );
            let client = client
                .as_mut()
                .ok_or_else(|| io::Error::other("fixture Node was not retained"))?;
            mcp::initialize(client, config, label).await?;
            let before = mcp::wait_for_pages(client, config, label).await?;
            let created = mcp::tool(
                client,
                config,
                &format!("{label}-new-page"),
                "new_page",
                json!({"url":"about:blank","background":true}),
            )
            .await?;
            let page = mcp::new_selected_page(&created, &mcp::page_ids(&before)?)?;
            let after = command(
                &mut control,
                config,
                &format!("{label}-targets-after"),
                2,
                "Target.getTargets",
                json!({}),
                None,
            )
            .await?;
            let targets: Vec<_> = target_ids(&after)?.difference(&previous).cloned().collect();
            ensure(
                targets.len() == 1,
                "the fixture must create exactly one owned page target",
            )?;
            let target = targets
                .into_iter()
                .next()
                .ok_or_else(|| io::Error::other("no owned target"))?;
            let attached = command(
                &mut control,
                config,
                &format!("{label}-attach-owned"),
                3,
                "Target.attachToTarget",
                json!({"targetId":target,"flatten":true}),
                None,
            )
            .await?;
            let session = attached["result"]["sessionId"]
                .as_str()
                .filter(|id| !id.is_empty() && id.len() <= 256)
                .ok_or_else(|| io::Error::other("no private page session"))?
                .to_owned();
            Ok((control, target, page, session))
        })
        .await;
        let (control, target, page, session) = match opening {
            Ok(opened) => opened,
            Err(error) => {
                return resources::failed_launch(config, label, error, &mut client, &mut browser)
                    .await;
            }
        };
        Ok(Self {
            id,
            nonce,
            target,
            page,
            label: label.into(),
            browser,
            client,
            control,
            session,
            next: 4,
        })
    }

    pub(super) async fn cdp(
        &mut self,
        config: &Config,
        step: &str,
        method: &str,
        params: Value,
        page: bool,
    ) -> Result<Value> {
        self.cdp_bounded(config, step, method, params, page, Duration::from_secs(15))
            .await
    }

    async fn cdp_bounded(
        &mut self,
        config: &Config,
        step: &str,
        method: &str,
        params: Value,
        page: bool,
        limit: Duration,
    ) -> Result<Value> {
        let id = self.next;
        self.next = self
            .next
            .checked_add(1)
            .ok_or_else(|| io::Error::other("fixture request IDs exhausted"))?;
        let request = command_message(id, method, params, page.then_some(self.session.as_str()));
        let result = command_bounded(
            &mut self.control,
            config,
            &format!("{}-{step}", self.label),
            request,
            limit,
        )
        .await?;
        ensure(
            result.get("error").is_none() && result.get("result").is_some(),
            "the real private CDP fixture command failed",
        )?;
        Ok(result)
    }

    pub(super) async fn warm_keychain(
        &mut self,
        config: &Config,
        url: &str,
        limit: Duration,
    ) -> Result<()> {
        config.write_json(
            "keychain-warmup-started.json",
            &json!({"v":1,"account":self.id,"label":self.label,
                "limit_seconds":limit.as_secs(),"url":url,"warmup_only":true,
                "full_exercise_required":true,"automatic_keychain_interaction":false}),
        )?;
        let result = self
            .cdp_bounded(
                config,
                "interactive-keychain-warmup",
                "Page.navigate",
                json!({"url":url}),
                true,
                limit,
            )
            .await?;
        ensure(
            result["result"].get("errorText").is_none(),
            "the owned interactive keychain fixture navigation failed",
        )?;
        config.write_json(
            "keychain-warmup-completed.json",
            &json!({"v":1,"account":self.id,"navigation_completed":true,
                "warmup_only":true,"full_exercise_required":true}),
        )
    }

    pub(super) async fn reject_foreign_target(
        &mut self,
        config: &Config,
        foreign: &str,
    ) -> Result<()> {
        let id = self.next;
        self.next += 1;
        let response = command(
            &mut self.control,
            config,
            &format!("{}-foreign-target", self.label),
            id,
            "Target.attachToTarget",
            json!({"targetId":foreign,"flatten":true}),
            None,
        )
        .await?;
        ensure(
            response["error"].is_object() && response.get("result").is_none(),
            "the account core accepted a foreign target",
        )
    }

    pub(super) async fn denied_cache_command(
        &mut self,
        config: &Config,
        step: &str,
        method: &str,
        params: Value,
    ) -> Result<()> {
        let id = self.next;
        self.next += 1;
        let response = command(
            &mut self.control,
            config,
            &format!("{}-{step}", self.label),
            id,
            method,
            params,
            Some(self.session.as_str()),
        )
        .await?;
        ensure(
            response["error"]["message"]
                .as_str()
                .is_some_and(|message| message.contains("Local service access is not allowed"))
                && response.get("result").is_none(),
            "the private CDP cache request was not specifically denied by local policy",
        )
    }

    pub(super) async fn navigate(&mut self, config: &Config, step: &str, url: &str) -> Result<()> {
        self.navigation_events(config, step, true).await?;
        let response = self
            .cdp(config, step, "Page.navigate", json!({"url":url}), true)
            .await?;
        ensure(
            response["result"].get("errorText").is_none(),
            "an explicitly permitted fixture navigation failed",
        )?;
        for attempt in 0..50 {
            let value = self.cdp(config, &format!("{step}-dom-{attempt}"), "Runtime.evaluate",
                json!({"expression":"({nonce:document.body?.dataset.cmFixture ?? '',href:location.href})","returnByValue":true}), true).await?;
            if value["result"]["result"]["value"]["nonce"].as_str() == Some(self.nonce.as_str())
                && value["result"]["result"]["value"]["href"].as_str() == Some(url)
            {
                self.navigation_events(config, step, false).await?;
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Err(io::Error::other("the owned fixture page never loaded its exact nonce").into())
    }

    pub(super) async fn denied_navigation(
        &mut self,
        config: &Config,
        step: &str,
        url: &str,
    ) -> Result<()> {
        self.navigation_events(config, step, true).await?;
        let response = self
            .cdp(config, step, "Page.navigate", json!({"url":url}), true)
            .await?;
        let error = response["result"]["errorText"].as_str().unwrap_or("");
        ensure(
            error.contains("ERR_NETWORK_ACCESS_DENIED") || error.contains("ERR_BLOCKED_BY_CLIENT"),
            "the fixture navigation was not explicitly denied by access policy",
        )?;
        self.navigation_events(config, step, false).await
    }

    async fn navigation_events(&mut self, config: &Config, step: &str, enable: bool) -> Result<()> {
        let action = if enable { "enable" } else { "disable" };
        for domain in ["Page", "Network"] {
            self.cdp(
                config,
                &format!("{step}-{domain}-{action}"),
                &format!("{domain}.{action}"),
                json!({}),
                true,
            )
            .await?;
        }
        Ok(())
    }

    pub(super) async fn script(&mut self, config: &Config, step: &str, body: &str) -> Result<()> {
        let marker = format!("PASS:{step}:{}", self.nonce);
        let function = format!(
            "async()=>{{{body};return {};}}",
            serde_json::to_string(&marker)?
        );
        let result = mcp::tool(
            self.client
                .as_mut()
                .ok_or_else(|| io::Error::other("the fixture Node already closed"))?,
            config,
            &format!("{}-{step}", self.label),
            "evaluate_script",
            json!({"pageId":self.page,"function":function,"waitForStableDom":false}),
        )
        .await?;
        ensure(
            mcp::text(&result).contains(&marker),
            "the browser script omitted its exact fixture assertion marker",
        )
    }

    pub(super) async fn image(&mut self, config: &Config, step: &str) -> Result<Value> {
        mcp::capture(
            self.client
                .as_mut()
                .ok_or_else(|| io::Error::other("the fixture Node already closed"))?,
            config,
            &format!("{}-{step}", self.label),
            &self.nonce,
            self.page,
        )
        .await
    }

    pub(super) async fn finish(&mut self) -> Result<()> {
        resources::close(&mut self.client, &mut self.browser)
            .await
            .result()
    }
}

#[path = "devtools_acceptance_local_driver_tests.rs"]
mod tests;
