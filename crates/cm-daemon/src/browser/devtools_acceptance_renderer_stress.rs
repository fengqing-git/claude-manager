//! Ignored real-core acceptance that stresses renderer startup after the Chromium rebuild:
//! hundreds of fresh renderer processes that lay out text at first paint — cross-site
//! iframes, popups, web-font and system-font documents, and dedicated, shared and service
//! workers plus OffscreenCanvas, an OfflineAudioContext, an AudioWorklet and a CSS paint
//! worklet at startup. It asserts that no renderer ends abnormally and that every realm of
//! every renderer reports the account's configured fingerprint, never the neutral profile a
//! renderer that lost the race to its configuration would show.
//!
//! Never run without explicit browser-test authorization. BROWSER_DEVTOOLS_ACCEPTANCE_CONFIG
//! names a dedicated config per run; every document is served by owned loopback fixtures and
//! the account proxy refuses every other destination, so no outside site is contacted.
//!
//! macOS:   CARGO_TARGET_DIR=<dir> cargo test -p cm-daemon --lib \
//!            browser::native::devtools_acceptance::renderer_stress -- --ignored --exact \
//!            browser::native::devtools_acceptance::renderer_stress::renderers_stay_configured_through_a_startup_storm
//! Windows: the same test path under native_windows (see the run notes in the task report).

#[path = "devtools_acceptance_renderer_stress_cdp.rs"]
mod cdp;
#[path = "devtools_acceptance_renderer_stress_crash.rs"]
mod crash;
#[path = "devtools_acceptance_renderer_stress_pages.rs"]
mod pages;
#[path = "devtools_acceptance_renderer_stress_profile.rs"]
mod profile;
#[path = "devtools_acceptance_renderer_stress_site.rs"]
mod site;
#[path = "devtools_acceptance_renderer_stress_verify.rs"]
mod verify;

use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cm_model::{
    BrowserLocalServiceTarget, Environment, InstanceId, InstanceName, Locale, Resources, Timezone,
};
use cm_store::{BrowserLocalServiceRecord, NewInstanceRecord, Store};
use jiff::Timestamp;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::mcp::{self, text};
use super::protocol::{RendererStress, ensure};
use super::{Config, Fixture, Result};
use crate::browser::local_services::{LocalLaunch, LocalServices};
use crate::browser::runtime::Launch;
use crate::instance::InstanceHandle;
use crate::mcp::FixtureMcp;
use crate::store_handle::StoreHandle;
use cdp::Monitor;
use pages::Role;
use profile::Expected;
use site::Site;
use verify::{Baseline, Expectation, Tally};

/// Defaults chosen to open several hundred documents (each one a fresh top renderer plus its
/// cross-site iframe renderers and workers) inside the 15-minute budget.
const WAVES: u32 = 40;
const DOCUMENTS_PER_WAVE: u32 = 9;
const FRAMES_PER_DOCUMENT: u32 = 4;
const MINIMUM_RENDERERS: u32 = 400;
const REPORT_LIMIT: Duration = Duration::from_secs(45);
const POLL_LIMIT: Duration = Duration::from_secs(50);
const RUN_BUDGET: Duration = Duration::from_secs(13 * 60);

struct Plan {
    waves: u32,
    documents_per_wave: u32,
    frames_per_document: u32,
    minimum_renderers: u32,
}

impl Plan {
    fn new(config: Option<RendererStress>) -> Self {
        let config = config.unwrap_or_default();
        Self {
            waves: config.waves.unwrap_or(WAVES).clamp(1, 400),
            documents_per_wave: config
                .documents_per_wave
                .unwrap_or(DOCUMENTS_PER_WAVE)
                .clamp(1, 32),
            frames_per_document: config
                .frames_per_document
                .unwrap_or(FRAMES_PER_DOCUMENT)
                .min(site::SITES as u32 - 1),
            minimum_renderers: config.minimum_renderers.unwrap_or(MINIMUM_RENDERERS),
        }
    }
}

/// One document to open this wave: its URL, what it must report, and the page ID once open.
struct Pending {
    url: String,
    expectation: Expectation,
    page: Option<u64>,
}

struct Storm<'a> {
    config: &'a Config,
    client: Option<FixtureMcp>,
    site: &'a Site,
    plan: Plan,
    expected: &'a Expected,
    baseline: Baseline,
    tally: Tally,
    documents_opened: u64,
    documents_closed: u64,
    waves_run: u32,
    counter: u64,
}

impl Storm<'_> {
    fn next_token(&mut self, prefix: &str) -> String {
        self.counter += 1;
        format!("{prefix}.{}", self.counter)
    }

    /// One MCP tool call, without the per-call evidence file the shared helper writes; the
    /// run opens and samples hundreds of pages, so only aggregate evidence is kept.
    async fn call(&mut self, name: &str, arguments: Value) -> Result<Value> {
        let client = self
            .client
            .as_mut()
            .ok_or_else(|| io::Error::other("the fixture MCP already closed"))?;
        let response = tokio::time::timeout(
            REPORT_LIMIT,
            client.request(
                json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":name,"arguments":arguments}}),
            ),
        )
        .await??;
        ensure(
            response.get("error").is_none()
                && response.get("result").is_some()
                && response["result"]["isError"] != true,
            "an MCP tool call failed during the storm",
        )?;
        Ok(response)
    }

    fn plan_document(&mut self, wave: u32, index: u32) -> Pending {
        let role = match index % 3 {
            0 => Role::Secure,
            1 => Role::Popup,
            _ => Role::Top,
        };
        let token = self.next_token(role.name());
        let frames = if role == Role::Frame {
            Vec::new()
        } else {
            (0..self.plan.frames_per_document)
                .map(|frame| ((wave + index + frame) as usize + 1) % site::SITES)
                .collect::<Vec<_>>()
        };
        let digits: String = frames
            .iter()
            .map(|site| char::from(b'0' + *site as u8))
            .collect();
        let digits = if digits.is_empty() {
            "-".to_owned()
        } else {
            digits
        };
        let (url, origin) = if role == Role::Secure {
            (
                self.site
                    .secure_url(&format!("doc/secure/{token}/{digits}")),
                self.secure_origin(),
            )
        } else {
            let host = (wave + index) as usize % site::SITES;
            (
                self.site
                    .public_url(host, &format!("doc/{}/{token}/{digits}", role.name())),
                self.public_origin(host),
            )
        };
        let child_frames = frames
            .iter()
            .enumerate()
            .map(|(frame, site)| Expectation {
                role: Role::Frame,
                token: format!("{token}.f{frame}"),
                origin: self.public_origin(*site),
                frames: Vec::new(),
            })
            .collect();
        Pending {
            url,
            expectation: Expectation {
                role,
                token,
                origin,
                frames: child_frames,
            },
            page: None,
        }
    }

    fn public_origin(&self, site: usize) -> String {
        format!("http://{}:{}", site::public_ip(site), self.site_port())
    }

    fn secure_origin(&self) -> String {
        // The host.cm.localhost origin, without the trailing /<nonce>/ path.
        let url = self.site.secure_url("");
        let without_scheme = url.strip_prefix("http://").unwrap_or(&url);
        let host = without_scheme.split('/').next().unwrap_or(without_scheme);
        format!("http://{host}")
    }

    fn site_port(&self) -> u16 {
        let url = self.site.public_url(0, "");
        url.rsplit(':')
            .next()
            .and_then(|tail| tail.split('/').next())
            .and_then(|port| port.parse().ok())
            .unwrap_or_default()
    }

    async fn open(&mut self, pending: &mut Pending) -> Result<()> {
        let before = mcp::listed_page_ids(&self.call("list_pages", json!({})).await?)?;
        let created = self
            .call("new_page", json!({"url":pending.url,"background":true}))
            .await?;
        let mut added: Vec<_> = mcp::listed_page_ids(&created)?
            .difference(&before)
            .copied()
            .collect();
        ensure(
            added.len() == 1,
            "opening a storm document did not create exactly one new page",
        )?;
        pending.page = added.pop();
        self.documents_opened += 1;
        Ok(())
    }

    async fn collect(&mut self, pending: &Pending) -> std::result::Result<Value, String> {
        let page = pending.page.ok_or("page was never opened".to_owned())?;
        let deadline = Instant::now() + POLL_LIMIT;
        loop {
            let evaluated = self
                .call(
                    "evaluate_script",
                    json!({"pageId":page,
                        "function":"() => (typeof window.cmStressResult==='string'?window.cmStressResult:null)",
                        "waitForStableDom":false}),
                )
                .await
                .map_err(|error| error.to_string())?;
            let content = pages::published_result(&text(&evaluated));
            if let Some(json) = content.find("CMOK:").map(|at| &content[at + 5..]) {
                let json = &json[..=json.rfind('}').ok_or("truncated report".to_owned())?];
                return serde_json::from_str(json)
                    .map_err(|error| format!("invalid report: {error}"));
            }
            if let Some(at) = content.find("CMERR:") {
                return Err(content[at + 6..].chars().take(200).collect());
            }
            if Instant::now() >= deadline {
                return Err("the document never published a report".to_owned());
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    async fn close(&mut self, pending: &Pending) {
        if let Some(page) = pending.page {
            let _ = self.call("close_page", json!({"pageId":page})).await;
            self.documents_closed += 1;
        }
    }

    async fn settle_baseline(&mut self) -> Result<()> {
        for role in [Role::Top, Role::Secure] {
            let token = self.next_token("baseline");
            let (url, origin) = if role == Role::Secure {
                (
                    self.site.secure_url(&format!("doc/secure/{token}/-")),
                    self.secure_origin(),
                )
            } else {
                (
                    self.site.public_url(0, &format!("doc/top/{token}/-")),
                    self.public_origin(0),
                )
            };
            let mut pending = Pending {
                url,
                expectation: Expectation {
                    role,
                    token,
                    origin,
                    frames: Vec::new(),
                },
                page: None,
            };
            self.open(&mut pending).await?;
            let report = self.collect(&pending).await.map_err(io::Error::other)?;
            ensure(
                report["realms"].is_array() && report["early"]["laidOut"] == true,
                "a baseline document did not settle",
            )?;
            self.baseline.add(role == Role::Secure, &report["realms"]);
            self.close(&pending).await;
        }
        let problems = self.baseline.problems(self.expected);
        self.config.write_json(
            "baseline.json",
            &json!({"v":1,"baseline_problems":problems,"expected":self.expected}),
        )?;
        ensure(
            problems.problems == 0,
            "the settled baseline does not match the configured account fingerprint",
        )
    }

    async fn run_wave(&mut self, wave: u32) -> Result<()> {
        let mut pending: Vec<_> = (0..self.plan.documents_per_wave)
            .map(|index| self.plan_document(wave, index))
            .collect();
        for document in &mut pending {
            self.open(document).await?;
        }
        for document in &pending {
            let report = self.collect(document).await;
            self.tally.document(
                report.as_ref().map_err(String::clone),
                &document.expectation,
                &self.baseline,
                self.expected,
            );
        }
        for document in &pending {
            self.close(document).await;
        }
        self.waves_run += 1;
        Ok(())
    }
}

async fn exercise(
    config: &Config,
    browser: &Fixture,
    instance: InstanceId,
    site: &Site,
    expected: &Expected,
) -> Result<Value> {
    let hub = browser.hub()?;
    let monitor = Monitor::start(Arc::clone(&hub)).await?;
    let client = FixtureMcp::spawn(
        &config.runtime,
        &config.output.join("instances"),
        instance,
        hub,
    )
    .await?;
    let mut storm = Storm {
        config,
        client: Some(client),
        site,
        plan: Plan::new(config.renderer_stress),
        expected,
        baseline: Baseline::default(),
        tally: Tally::default(),
        documents_opened: 0,
        documents_closed: 0,
        waves_run: 0,
        counter: 0,
    };
    {
        let client = storm.client.as_mut().expect("the fixture MCP is present");
        mcp::initialize(client, config, "storm").await?;
        mcp::wait_for_pages(client, config, "storm").await?;
    }
    let outcome = async {
        storm.settle_baseline().await?;
        let started = Instant::now();
        for wave in 0..storm.plan.waves {
            storm.run_wave(wave).await?;
            ensure(
                monitor.crashes() == 0,
                "a renderer crash event arrived during the run",
            )?;
            if started.elapsed() >= RUN_BUDGET {
                break;
            }
        }
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
    }
    .await;
    let monitor = monitor.finish().await;
    if let Some(client) = storm.client.take() {
        let _ = client.disconnect().await;
    }
    outcome?;
    let crashes = monitor["crashes"].as_u64().unwrap_or(u64::MAX);
    let evidence = json!({
        "waves_run": storm.waves_run,
        "documents_opened": storm.documents_opened,
        "documents_closed": storm.documents_closed,
        "documents_verified": storm.tally.documents,
        "documents_by_role": storm.tally.documents_by_role,
        "realms_verified": storm.tally.realms,
        "signatures_checked": storm.tally.signatures_checked,
        "early_layout_sampled": storm.tally.early_laid_out,
        "web_fonts_loaded": storm.tally.web_fonts_loaded,
        "web_fonts_not_loaded": storm.tally.web_fonts_not_loaded,
        "webgl_unavailable_realms": storm.tally.webgl_unavailable,
        "neutral_like_realms": storm.tally.neutral_like,
        "fingerprint_problems": storm.tally.problems,
        "fingerprint_problem_examples": storm.tally.examples,
        "monitor": monitor,
        "site": site.observe(),
        "expected_fingerprint": expected,
    });
    config.write_json("renderer-stress-evidence.json", &evidence)?;
    let renderer_targets = targets_created(&monitor);
    ensure(crashes == 0, "a renderer ended abnormally during the run")?;
    ensure(
        storm.tally.problems == 0,
        "a renderer realm did not report the configured account fingerprint",
    )?;
    ensure(
        storm.tally.neutral_like == 0,
        "a renderer reported the neutral fallback profile",
    )?;
    ensure(
        renderer_targets >= u64::from(storm.plan.minimum_renderers),
        "the run did not create enough renderer targets to stress startup",
    )?;
    ensure(
        storm.tally.documents >= u64::from(storm.plan.documents_per_wave),
        "too few documents were verified",
    )?;
    Ok(evidence)
}

/// Page, iframe and worker targets the browser announced: the fixture's proxy for the number
/// of renderer and worker processes it started.
fn targets_created(monitor: &Value) -> u64 {
    monitor["events"]["targets_created"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(kind, _)| {
            matches!(
                kind.as_str(),
                "page" | "iframe" | "worker" | "shared_worker" | "service_worker"
            )
        })
        .filter_map(|(_, count)| count.as_u64())
        .sum()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a fresh real production-core profile and owned loopback fixtures; requires explicit authorization and BROWSER_DEVTOOLS_ACCEPTANCE_CONFIG"]
async fn renderers_stay_configured_through_a_startup_storm() -> Result<()> {
    let config = Config::load()?;
    let core: Value = serde_json::from_slice(&std::fs::read(config.core_manifest())?)?;
    ensure(
        core["local_services_gate"] == 1,
        "the renderer stress fixture needs a core with the request-context gate",
    )?;
    let algorithm = core["fingerprint_algorithm"].as_u64().unwrap_or_default();
    ensure(
        algorithm == u64::from(cm_store::BROWSER_FINGERPRINT_VERSION),
        "the core's fingerprint algorithm is not the current account version",
    )?;
    config.write_json(
        "renderer-stress-started.json",
        &json!({"v":1,"started_utc":Timestamp::now(),
            "scope":"fresh core profile; owned loopback sites behind the account proxy and one granted local service; no outside site",
            "core_manifest_sha256":config.core_manifest_sha256,"runtime_manifest_sha256":config.runtime_manifest_sha256}),
    )?;

    let processors = profile::host_processors();
    let memory = cm_platform::physical_memory_bytes()?;
    let mut store = Store::open_in_memory()?;
    let seed = distinguishing_seed(processors, memory);
    let account = store.create_instance(NewInstanceRecord {
        id: InstanceId::generate(),
        name: InstanceName::parse("CM Renderer Stress")?,
        color: None,
        proxy_id: None,
        environment: Environment {
            timezone: Timezone::utc(),
            locale: Locale::parse("en_US.UTF-8")?,
        },
        resources: Resources::DEFAULT,
        hardware: cm_model::HardwareProfile::default(),
        share_sessions: false,
        sync_host_sessions: false,
        claude_version: None,
        created_at: Timestamp::now(),
    })?;
    let mut identity = store.browser_identity(account.id)?;
    identity.seed = seed.into();
    let expected = Expected::new(&identity.seed, processors, memory);
    config.write_json(
        "renderer-stress-account.json",
        &json!({"v":1,"account":account.id,"host_processors":processors,"host_memory_bytes":memory,
            "algorithm_version":identity.algorithm_version,"expected_fingerprint":expected,
            "seed_distinguishes_neutral":expected.concurrency_tells_neutral_apart || expected.memory_tells_neutral_apart}),
    )?;

    let crash = crash::snapshot(&config.core);
    let fonts = site::load_fonts(&[])?;
    let site = Site::start(InstanceId::generate().as_uuid().simple().to_string(), fonts).await?;
    let service = LocalServices::new(StoreHandle::new(store), CancellationToken::new());
    service
        .set(BrowserLocalServiceRecord {
            instance: account.id,
            target: BrowserLocalServiceTarget::Host,
            port: site.host_port,
            enabled: true,
        })
        .await?;

    let profile_dir = config
        .output
        .join("profiles")
        .join(account.id.to_string())
        .join("browser");
    cm_platform::create_private_dir(
        profile_dir
            .parent()
            .ok_or_else(|| io::Error::other("fixture profile has no parent"))?,
    )?;
    let (identity, key) = super::with_account_key(identity)?;
    let launch = Launch {
        encryption_key: Some(key),
        local: Some(LocalLaunch {
            service: Arc::clone(&service),
            guest: InstanceHandle::unstarted_browser_fixture(),
        }),
        identity,
        instance: account.clone(),
        profile: profile_dir.clone(),
        url: "about:blank".parse()?,
        network: Arc::clone(&site.network),
        location: None,
        ui_language: None,
    };
    let mut browser = Fixture::launch(&config, launch).await?;
    let operations = exercise(&config, &browser, account.id, &site, &expected).await;
    let closed = browser.close().await;
    let new_reports = crash.new_reports();
    let no_new_core_reports = new_reports["available"] != true
        || new_reports["fixture_core_reports"]
            .as_array()
            .is_none_or(Vec::is_empty);
    let passed = operations.is_ok() && closed.is_ok() && !browser.alive() && no_new_core_reports;
    config.write_json(
        "renderer-stress-receipt.json",
        &json!({"v":1,"finished_utc":Timestamp::now(),"passed":passed,"account":account.id,
            "operations_passed":operations.is_ok(),"operation_error":operations.as_ref().err().map(ToString::to_string),
            "close_error":closed.as_ref().err().map(ToString::to_string),"browser_alive_after_close":browser.alive(),
            "operating_system_crash_reports":new_reports,"no_new_core_crash_reports":no_new_core_reports,
            "site":site.observe(),
            "core_manifest_sha256":config.core_manifest_sha256,"runtime_manifest_sha256":config.runtime_manifest_sha256}),
    )?;
    operations?;
    closed?;
    ensure(!browser.alive(), "the fixture browser outlived its close")?;
    ensure(
        no_new_core_reports,
        "the operating system recorded a new crash report for the fixture core",
    )
}

fn distinguishing_seed(processors: u32, memory: u64) -> [u8; 32] {
    profile::distinguishing_seed(processors, memory, || {
        let mut seed = [0; 32];
        getrandom::fill(&mut seed).expect("the system RNG provides a fixture seed");
        seed
    })
}
