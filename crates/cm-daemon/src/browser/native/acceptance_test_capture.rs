use super::super::runtime_cdp::Cdp;
use super::Result;
use super::checks::{sandbox, validate_sandbox};
use super::protocol::{Config, ensure};
use cm_model::InstanceId;
use cm_platform::ProcessIdentity;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::time::Instant;

pub(super) struct Capture {
    output: PathBuf,
    nonce: String,
    completed: bool,
}

impl Capture {
    pub(super) async fn begin(
        config: &Config,
        account: InstanceId,
        phase: u8,
        first_account: bool,
        cdp: &mut Cdp,
    ) -> Result<Option<Self>> {
        if !config.packet_capture_gate || phase != 1 || !first_account {
            return Ok(None);
        }
        let host = std::process::id();
        let processes = stable_processes(cdp, config, host).await?;
        let mut random = [0u8; 16];
        getrandom::fill(&mut random).map_err(std::io::Error::other)?;
        let nonce = random
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let request = json!({"version":1,"owner":"claude-manager/native-packet-capture-v1",
            "account":account,"phase":phase,"uid":nix::unistd::geteuid().as_raw(),
            "host_pid":host,"nonce":nonce,"created_unix_ms":unix_ms()?,"processes":processes});
        let bytes = serde_json::to_vec_pretty(&request)?;
        ensure(bytes.len() <= 16384, "capture request exceeds its bound")?;
        let digest: String = Sha256::digest(&bytes)
            .iter()
            .map(|value| format!("{value:02x}"))
            .collect();
        write_new(&config.output.join("capture-request.json"), &bytes)?;
        let mut capture = Self {
            output: config.output.clone(),
            nonce,
            completed: false,
        };
        let started = tokio::time::timeout(Duration::from_secs(600), async {
            loop {
                if let Some(marker) = marker(&capture.output.join("capture-started.json"))? {
                    ensure(
                        marker["version"] == 1
                            && marker["nonce"] == capture.nonce
                            && marker["request_sha256"] == digest
                            && marker["listening"] == true,
                        "packet capture marker differs from the requested process set",
                    )?;
                    return Ok::<_, Box<dyn std::error::Error + Send + Sync>>(());
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await;
        if !matches!(started, Ok(Ok(()))) {
            capture.complete(false)?;
        }
        started??;
        Ok(Some(capture))
    }

    pub(super) fn complete(&mut self, passed: bool) -> Result<()> {
        write_new(
            &self.output.join("capture-complete.json"),
            &serde_json::to_vec_pretty(
                &json!({"version":1,"nonce":self.nonce,"network_checks_passed":passed,
                "completed_unix_ms":unix_ms()?}),
            )?,
        )?;
        self.completed = true;
        Ok(())
    }

    pub(super) async fn finish(&mut self, passed: bool) -> Result<()> {
        self.complete(passed)?;
        tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                if let Some(marker) = marker(&self.output.join("capture-finished.json"))? {
                    ensure(
                        marker["version"] == 1
                            && marker["nonce"] == self.nonce
                            && marker["capture_completed"] == true
                            && marker["returncode"] == 0,
                        "packet capture failed or ended before the network checks",
                    )?;
                    return Ok::<_, Box<dyn std::error::Error + Send + Sync>>(());
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await?
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        if !self.completed {
            let _ = self.complete(false);
        }
    }
}

fn process(pid: u32, role: &str) -> Result<Option<Value>> {
    let Some(identity) = ProcessIdentity::of(pid)? else {
        return Ok(None);
    };
    Ok(Some(
        json!({"pid":pid,"role":role,"start_time_us":identity.start_time_us,
        "executable":identity.executable}),
    ))
}

fn snapshot(policies: &Value, host: u32) -> Result<Option<Vec<Value>>> {
    let mut processes = vec![process(host, "test-host")?.ok_or("capture test host exited")?];
    let mut seen = std::collections::BTreeSet::from([host]);
    for row in policies["processes"]
        .as_array()
        .ok_or("missing capture processes")?
    {
        let pid = u32::try_from(row["pid"].as_u64().ok_or("missing capture PID")?)?;
        ensure(
            pid > 1 && seen.insert(pid),
            "invalid or duplicate capture PID",
        )?;
        let role = row["role"].as_str().ok_or("missing capture role")?;
        ensure(
            ["browser", "renderer", "gpu", "utility"].contains(&role),
            "unknown capture role",
        )?;
        let Some(current) = process(pid, role)? else {
            return Ok(None);
        };
        processes.push(current);
    }
    ensure(
        (5..=64).contains(&processes.len()),
        "invalid capture process count",
    )?;
    processes.sort_unstable_by_key(|process| process["pid"].as_u64());
    Ok(Some(processes))
}

#[derive(Default)]
struct StableSet {
    processes: Vec<Value>,
    since: Option<Instant>,
}

impl StableSet {
    fn observe(
        &mut self,
        processes: Option<Vec<Value>>,
        now: Instant,
        policy_retries: bool,
    ) -> bool {
        let Some(processes) = processes else {
            self.processes.clear();
            self.since = None;
            return false;
        };
        if self.processes != processes || policy_retries || self.since.is_none() {
            self.processes = processes;
            self.since = Some(now);
        }
        self.since
            .is_some_and(|since| now.duration_since(since) >= Duration::from_secs(2))
    }
}

async fn stable_processes(cdp: &mut Cdp, config: &Config, host: u32) -> Result<Vec<Value>> {
    let began = Instant::now();
    let mut observations = Vec::new();
    let outcome = tokio::time::timeout(Duration::from_secs(10), async {
        let mut stable = StableSet::default();
        loop {
            let policies = sandbox(cdp, config).await?;
            validate_sandbox(&policies)?;
            let processes = snapshot(&policies, host)?;
            let retries = policies["startup_observations"]
                .as_array()
                .map_or(0, Vec::len);
            let ready = stable.observe(processes, Instant::now(), retries != 0);
            observations.push(
                json!({"elapsed_ms":began.elapsed().as_millis(),"ready":ready,
                "policy_retries":retries,"processes":stable.processes}),
            );
            if ready {
                return Ok::<_, Box<dyn std::error::Error + Send + Sync>>((
                    stable.processes,
                    policies,
                ));
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await;
    let passed = matches!(&outcome, Ok(Ok(_)));
    let policies = match &outcome {
        Ok(Ok((_, policies))) => policies.clone(),
        _ => Value::Null,
    };
    let evidence = json!({"passed":passed,"quiet_required_ms":2000,"deadline_ms":10000,
        "elapsed_ms":began.elapsed().as_millis(),"observations":observations,"policies":policies});
    write_new(
        &config.output.join("capture-stability.json"),
        &serde_json::to_vec_pretty(&evidence)?,
    )?;
    let (processes, _) = outcome??;
    Ok(processes)
}

fn unix_ms() -> Result<u64> {
    Ok(u64::try_from(
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis(),
    )?)
}

fn write_new(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

fn marker(path: &std::path::Path) -> Result<Option<Value>> {
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let metadata = file.metadata()?;
    ensure(
        metadata.is_file()
            && metadata.nlink() == 1
            && metadata.mode() & 0o077 == 0
            && metadata.uid() == nix::unistd::geteuid().as_raw()
            && metadata.len() <= 16384,
        "capture marker is not a private owned file",
    )?;
    let mut bytes = Vec::new();
    file.take(16385).read_to_end(&mut bytes)?;
    ensure(bytes.len() <= 16384, "capture marker exceeds its bound")?;
    match serde_json::from_slice(&bytes) {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.is_eof() => Ok(None),
        Err(error) => Err(error.into()),
    }
}

#[test]
fn capture_quiet_window_resets_on_changed_identity_or_incomplete_observation() {
    let began = Instant::now();
    let original = vec![json!({"pid":42,"start_time_us":100})];
    let mut window = StableSet::default();
    assert!(!window.observe(Some(original.clone()), began, false));
    assert!(!window.observe(
        Some(original.clone()),
        began + Duration::from_millis(1999),
        false
    ));
    assert!(window.observe(
        Some(original.clone()),
        began + Duration::from_secs(2),
        false
    ));
    let changed = vec![json!({"pid":42,"start_time_us":101})];
    assert!(!window.observe(Some(changed.clone()), began + Duration::from_secs(3), false));
    assert!(!window.observe(None, began + Duration::from_secs(4), false));
    assert!(!window.observe(Some(changed.clone()), began + Duration::from_secs(5), false));
    assert!(!window.observe(Some(changed.clone()), began + Duration::from_secs(7), true));
    assert!(window.observe(Some(changed), began + Duration::from_secs(9), false));
}

#[test]
fn capture_quiet_window_waits_again_when_a_spare_renderer_appears() {
    let began = Instant::now();
    let original = vec![json!({"pid":42,"role":"browser"})];
    let mut expanded = original.clone();
    expanded.push(json!({"pid":43,"role":"renderer"}));
    let mut window = StableSet::default();
    assert!(!window.observe(Some(original), began, false));
    assert!(!window.observe(
        Some(expanded.clone()),
        began + Duration::from_secs(1),
        false
    ));
    assert!(!window.observe(
        Some(expanded.clone()),
        began + Duration::from_millis(2999),
        false
    ));
    assert!(window.observe(Some(expanded), began + Duration::from_secs(3), false));
}
