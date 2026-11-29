// Uses the same private fixture as native_account_acceptance, with a signed diagnostic Core.
use super::{Bundle, Config, Result, round};
use cm_model::{Environment, InstanceId, InstanceName, Locale, Resources, Timezone};
use cm_netstack::{NetConfig, NetStack};
use cm_platform::code_signature::SigningIdentity;
use cm_store::{NewInstanceRecord, Store};
use jiff::Timestamp;
use serde_json::{Value, json};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::sync::Arc;

async fn exercise(config: &Config) -> Result<Value> {
    let signer = SigningIdentity::for_signed_file(&config.launcher)?;
    let bundle = Arc::new(Bundle::load(
        &config.bundle,
        &config.launcher,
        signer,
        true,
    )?);
    let mut store = Store::open_in_memory()?;
    let account = store.create_instance(NewInstanceRecord {
        id: InstanceId::generate(),
        name: InstanceName::parse("Native quick cookie restart")?,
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
    fs::DirBuilder::new()
        .mode(0o700)
        .create(config.output.join(account.id.to_string()))?;
    let network = Arc::new(NetStack::new(NetConfig::new(
        config.account_proxy(account.id, false).await?,
    )));
    let result = async {
        let mut rounds = Vec::new();
        for phase in 1..=2 {
            let result = round(
                config,
                &store,
                &account,
                network.clone(),
                bundle.clone(),
                phase,
                false,
            )
            .await?;
            let elapsed = result["cookie_write_to_close_ms"]
                .as_u64()
                .ok_or("missing quick shutdown timing")?;
            if elapsed > 20_000 {
                return Err("quick shutdown exceeded the pre-commit test window".into());
            }
            rounds.push(result);
        }
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(
            json!({"account":account.id,"rounds":rounds,"cookie_persisted_before_periodic_commit":true}),
        )
    }
    .await;
    network.shutdown().await;
    result
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires a signed real Core, GUI and dedicated BROWSER_NATIVE_ACCEPTANCE_CONFIG"]
async fn native_quick_cookie_restart() {
    let config = Config::load().expect("private cookie restart configuration");
    let result = exercise(&config).await;
    let report = match &result {
        Ok(value) => json!({"passed":true,"result":value}),
        Err(error) => json!({"passed":false,"error":error.to_string()}),
    };
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(config.output.join("cookie-restart-result.json"))
        .unwrap();
    file.write_all(&serde_json::to_vec_pretty(&report).unwrap())
        .unwrap();
    assert!(
        result.is_ok(),
        "native quick cookie restart failed: {report}"
    );
}
