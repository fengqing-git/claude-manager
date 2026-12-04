//! Ignored real-core fixture for moving an account to a newer core. A profile an older core
//! created and closed is opened twice by the new core, refused by the older one, then converted
//! to another account key and opened again. Never run without explicit browser-test
//! authorization. BROWSER_DEVTOOLS_ACCEPTANCE_CONFIG names the new core;
//! BROWSER_UPGRADE_PREVIOUS_APP names a folder holding `MacOS/cm-browser-launcher` and
//! `Resources/browser` with the older production core; on Windows it is that core's own folder.
//! On macOS the conversion uses the core installed beside the test program, so the program must
//! run from the new core's own `MacOS` folder.
//! Pages come from an owned loopback server behind an owned SOCKS5 proxy; no real site is
//! contacted.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cm_model::{
    BrowserKeyId, Environment, Instance, InstanceId, InstanceName, Locale, Resources, Timezone,
};
use cm_platform::BrowserEncryptionKey;
use cm_store::{BrowserIdentity, NewInstanceRecord, Store};
use jiff::Timestamp;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::lan::{PUBLIC, PublicSite, RecordingProxy, script_result};
use super::mcp::{initialize, new_selected_page, page_ids, tool, wait_for_pages};
use super::protocol::{digest, ensure};
use super::{Config, Fixture, Result, with_account_key};
use crate::browser::rekey::{self, ProfileCopy};
use crate::browser::runtime::Launch;
use crate::mcp::FixtureMcp;

const STORE: &str = r"
const cmDatabase=()=>new Promise((done,fail)=>{const r=indexedDB.open('cm',1);r.onupgradeneeded=()=>r.result.createObjectStore('v');r.onsuccess=()=>done(r.result);r.onerror=()=>fail(r.error);});
const cmRequest=r=>new Promise((done,fail)=>{r.onsuccess=()=>done(r.result);r.onerror=()=>fail(r.error);});
";

const COLLECT: &str = r#"
const cmHash=b=>{let a=0x811c9dc5;for(let i=0;i<b.length;i++)a=Math.imul(a^b[i],0x01000193);return (a>>>0).toString(16).padStart(8,'0');};
const cmCollect=async()=>{
  const n=navigator,s=screen,fixed={},engine={};
  Object.assign(fixed,{hardwareConcurrency:n.hardwareConcurrency,platform:n.platform,vendor:n.vendor,language:n.language,webdriver:n.webdriver,touch:n.maxTouchPoints,
    screen:[s.width,s.height,s.availWidth,s.availHeight,s.colorDepth,devicePixelRatio],
    timezone:Intl.DateTimeFormat().resolvedOptions().timeZone,locale:Intl.DateTimeFormat().resolvedOptions().locale,
    date:new Date(0).toLocaleString(),number:(1234567.891).toLocaleString()});
  const c=document.createElement('canvas');c.width=240;c.height=60;const x=c.getContext('2d',{willReadFrequently:true});
  const widths=[];
  for(const f of ['Arial','Helvetica Neue','Times New Roman','Courier New','Georgia','Verdana','Menlo','Monaco','Futura','Optima','Avenir','Gill Sans','PingFang TC','Hiragino Sans','Noto Sans','Calibri','Segoe UI']){x.font='32px "'+f+'",monospace';widths.push(Math.round(x.measureText('mmmmmmmmlli10OQ@').width*64));}
  fixed.fonts=widths.join(',');
  x.font='18px serif';x.fillStyle='rgb(10,20,30)';x.fillText('Cm Ωé 漢 fp',4,30);x.globalAlpha=0.5;x.fillStyle='rgb(200,90,40)';x.beginPath();x.arc(150,30,25,0,6);x.fill();
  engine.canvas=cmHash(x.getImageData(0,0,240,60).data);
  const g=document.createElement('canvas').getContext('webgl');
  if(g){const e=g.getExtension('WEBGL_debug_renderer_info');fixed.webgl=[g.getParameter(e.UNMASKED_VENDOR_WEBGL),g.getParameter(e.UNMASKED_RENDERER_WEBGL),g.getParameter(g.MAX_TEXTURE_SIZE)];engine.webglExtensions=g.getSupportedExtensions().join(',');}
  const o=new OfflineAudioContext(1,4410,44100),k=o.createOscillator(),m=o.createDynamicsCompressor();k.type='triangle';k.frequency.value=1000;k.connect(m);m.connect(o.destination);k.start();
  const samples=(await o.startRendering()).getChannelData(0);engine.audio=cmHash(new Uint8Array(samples.buffer,samples.byteOffset,samples.byteLength));
  engine.languages=n.languages.join(',');engine.agent=n.userAgent;
  return {fixed,engine};
};
"#;

fn seed_script(nonce: &str) -> Result<String> {
    Ok(format!(
        "async () => {{{STORE}{COLLECT}const v={};localStorage.setItem('cm',v);document.cookie='cm_login='+v+'; max-age=864000; path=/';const d=await cmDatabase();await cmRequest(d.transaction('v','readwrite').objectStore('v').put(v,'k'));d.close();return {{storage:localStorage.getItem('cm'),cookie:document.cookie,indexed:v,...await cmCollect()}};}}",
        serde_json::to_string(nonce)?
    ))
}

fn read_script() -> String {
    format!(
        "async () => {{{STORE}{COLLECT}const d=await cmDatabase();const indexed=await cmRequest(d.transaction('v').objectStore('v').get('k'));d.close();return {{storage:localStorage.getItem('cm'),cookie:document.cookie,indexed,...await cmCollect()}};}}"
    )
}

/// One account with its closed profile folder.
struct Account {
    instance: Instance,
    identity: BrowserIdentity,
    key: [u8; 32],
    profile: PathBuf,
}

impl Account {
    fn launch(&self, proxy: &RecordingProxy) -> Result<Launch> {
        Ok(Launch {
            encryption_key: Some(BrowserEncryptionKey::from_bytes(self.key)),
            local: None,
            identity: self.identity.clone(),
            instance: self.instance.clone(),
            profile: self.profile.clone(),
            url: "about:blank".parse()?,
            network: Arc::clone(&proxy.network),
            location: None,
            ui_language: None,
        })
    }
}

struct Run<'a> {
    config: &'a Config,
    proxy: &'a RecordingProxy,
    url: &'a str,
}

impl Run<'_> {
    async fn open(&self, label: &str, account: &Account, script: &str) -> Result<Value> {
        let mut browser = Fixture::launch(self.config, account.launch(self.proxy)?).await?;
        let observed = self
            .exercise(label, &browser, account.instance.id, script)
            .await;
        let closed = browser.close().await;
        let mut observed = observed?;
        closed?;
        ensure(!browser.alive(), "the fixture browser outlived its close")?;
        observed["profile"] = profile_state(&account.profile)?;
        Ok(observed)
    }

    async fn exercise(
        &self,
        label: &str,
        browser: &Fixture,
        instance: InstanceId,
        script: &str,
    ) -> Result<Value> {
        let config = self.config;
        let mut client = FixtureMcp::spawn(
            &config.runtime,
            &config.output.join(format!("instances-{label}")),
            instance,
            browser.hub()?,
        )
        .await?;
        initialize(&mut client, config, label).await?;
        let before = wait_for_pages(&mut client, config, label).await?;
        let created = tool(
            &mut client,
            config,
            &format!("{label}-new-page"),
            "new_page",
            json!({"url":"about:blank","background":true}),
        )
        .await?;
        let page = new_selected_page(&created, &page_ids(&before)?)?;
        tool(
            &mut client,
            config,
            &format!("{label}-navigate"),
            "navigate_page",
            json!({"pageId":page,"type":"url","url":self.url,"timeout":20000}),
        )
        .await?;
        let read = tool(
            &mut client,
            config,
            &format!("{label}-read"),
            "evaluate_script",
            json!({"pageId":page,"function":script,"waitForStableDom":false}),
        )
        .await?;
        let observed = script_result(&read)?;
        tool(
            &mut client,
            config,
            &format!("{label}-close"),
            "close_page",
            json!({"pageId":page}),
        )
        .await?;
        tokio::time::timeout(Duration::from_secs(20), client.disconnect()).await??;
        Ok(observed)
    }
}

/// What a closed profile holds: its version stamp, where cookies live and how they are sealed.
fn profile_state(profile: &Path) -> Result<Value> {
    let cookies = ["Default/Cookies", "Default/Network/Cookies"]
        .into_iter()
        .find(|name| profile.join(name).is_file())
        .ok_or_else(|| io::Error::other("the profile has no cookie database"))?;
    let read_only = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY;
    let sealed: Vec<u8> = rusqlite::Connection::open_with_flags(profile.join(cookies), read_only)?
        .query_row(
            "SELECT encrypted_value FROM cookies WHERE name = 'cm_login'",
            [],
            |row| row.get(0),
        )?;
    let web_data: String =
        rusqlite::Connection::open_with_flags(profile.join("Default/Web Data"), read_only)?
            .query_row("SELECT value FROM meta WHERE key = 'version'", [], |row| {
                row.get(0)
            })?;
    Ok(json!({
        "last_version": fs::read_to_string(profile.join("Last Version"))?.trim(),
        "cookies": cookies,
        "seal": String::from_utf8_lossy(sealed.get(..3).unwrap_or_default()),
        "web_data": web_data,
    }))
}

fn copy_profile(from: &Path, to: &Path) -> Result<()> {
    cm_platform::create_private_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (kind, target) = (entry.file_type()?, to.join(entry.file_name()));
        if kind.is_dir() {
            copy_profile(&entry.path(), &target)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn previous_core(config: &Config) -> Result<Config> {
    let app = PathBuf::from(
        std::env::var_os("BROWSER_UPGRADE_PREVIOUS_APP")
            .ok_or_else(|| io::Error::other("BROWSER_UPGRADE_PREVIOUS_APP is required"))?,
    )
    .canonicalize()?;
    let app = cm_platform::without_verbatim_prefix(&app);
    let mut previous = Config {
        v: 1,
        core: if cfg!(windows) {
            app.clone()
        } else {
            app.join("Resources/browser")
        },
        launcher: (!cfg!(windows)).then(|| app.join("MacOS/cm-browser-launcher")),
        runtime: config.runtime.clone(),
        output: config.output.clone(),
        core_manifest_sha256: String::new(),
        runtime_manifest_sha256: config.runtime_manifest_sha256.clone(),
        interactive_keychain_warmup_seconds: 0,
        lan: None,
        console_lines: None,
        renderer_stress: None,
    };
    previous.core_manifest_sha256 = digest(&previous.core_manifest(), 4 * 1024 * 1024)?;
    Ok(previous)
}

fn create(store: &mut Store, name: &str) -> Result<Instance> {
    Ok(store.create_instance(NewInstanceRecord {
        id: InstanceId::generate(),
        name: InstanceName::parse(name)?,
        color: None,
        proxy_id: None,
        environment: Environment {
            timezone: Timezone::parse("Asia/Taipei")?,
            locale: Locale::parse("zh_TW.UTF-8")?,
        },
        resources: Resources::DEFAULT,
        hardware: cm_model::HardwareProfile::default(),
        share_sessions: false,
        sync_host_sessions: false,
        claude_version: None,
        created_at: Timestamp::now(),
    })?)
}

fn same_account(label: &'static str, before: &Value, after: &Value) -> Result<()> {
    ensure(
        ["storage", "cookie", "indexed", "fixed"]
            .iter()
            .all(|field| before[*field] == after[*field] && !after[*field].is_null()),
        label,
    )
}

async fn exercise(config: &Config, steps: &mut Vec<Value>) -> Result<()> {
    let previous = previous_core(config)?;
    let nonce = format!("cm-upgrade-{}", InstanceId::generate().as_uuid().simple());
    let site = PublicSite::start(&nonce).await?;
    let proxy = RecordingProxy::start(site.port).await?;
    let url = format!("http://{PUBLIC}:{}/", site.port);
    let mut store = Store::open_in_memory()?;
    let instance = create(&mut store, "CM Upgrade Fixture")?;
    let (identity, _) = with_account_key(store.browser_identity(instance.id)?)?;
    let profile = config
        .output
        .join("profiles")
        .join(instance.id.to_string())
        .join("browser");
    fs::create_dir(config.output.join("profiles"))?;
    cm_platform::create_private_dir(&config.output.join("profiles"))?;
    cm_platform::create_private_dir(
        profile
            .parent()
            .ok_or_else(|| io::Error::other("fixture profile has no parent"))?,
    )?;
    let mut account = Account {
        instance,
        identity,
        key: [0; 32],
        profile,
    };
    getrandom::fill(&mut account.key)?;
    let run = |config| Run {
        config,
        proxy: &proxy,
        url: &url,
    };
    let (old, new) = (run(&previous), run(config));

    let seeded = old.open("old", &account, &seed_script(&nonce)?).await?;
    steps.push(json!({"step":"seeded by the older core","observed":seeded}));
    ensure(
        seeded["cookie"] == format!("cm_login={nonce}") && seeded["indexed"] == nonce.as_str(),
        "the older core did not keep the seeded data",
    )?;
    let first = new.open("new-1", &account, &read_script()).await?;
    steps.push(json!({"step":"first open by the new core","observed":first}));
    same_account(
        "the new core changed the account's data or identity",
        &seeded,
        &first,
    )?;
    ensure(
        first["profile"]["cookies"] == seeded["profile"]["cookies"]
            && first["profile"]["seal"] == "cm1",
        "the new core moved or resealed the cookies",
    )?;
    let second = new.open("new-2", &account, &read_script()).await?;
    steps.push(json!({"step":"second open by the new core","observed":second}));
    same_account("reopening changed the account", &seeded, &second)?;
    ensure(
        first["engine"] == second["engine"],
        "the new core's readings are not stable across a reopen",
    )?;

    let refused = match Fixture::launch(&previous, account.launch(&proxy)?).await {
        Ok(mut browser) => {
            browser.close().await?;
            return Err(io::Error::other("the older core opened a newer profile").into());
        }
        Err(error) => error.to_string(),
    };
    let after = new.open("new-3", &account, &read_script()).await?;
    steps.push(
        json!({"step":"refused by the older core, then reopened","refusal":refused,"observed":after}),
    );
    same_account("the refused open damaged the profile", &seeded, &after)?;

    let copy = config
        .output
        .join("convert")
        .join(account.instance.id.to_string())
        .join("browser");
    cm_platform::create_private_dir(
        copy.parent()
            .ok_or_else(|| io::Error::other("fixture copy has no parent"))?,
    )?;
    copy_profile(&account.profile, &copy)?;
    let target = create(&mut store, "CM Upgrade Copy")?;
    let mut key = [0; 32];
    getrandom::fill(&mut key)?;
    #[cfg(windows)]
    Fixture::convert_with(config)?;
    let left_out = rekey::rekey(
        ProfileCopy {
            instance: account.instance.clone(),
            target: target.id,
            profile: copy.clone(),
            identity: account.identity.clone(),
            source_key: Some(BrowserEncryptionKey::from_bytes(account.key)),
            target_key: BrowserEncryptionKey::from_bytes(key),
        },
        &CancellationToken::new(),
    )
    .await?;
    let profile = config
        .output
        .join("profiles")
        .join(target.id.to_string())
        .join("browser");
    cm_platform::create_private_dir(
        profile
            .parent()
            .ok_or_else(|| io::Error::other("fixture profile has no parent"))?,
    )?;
    fs::rename(&copy, &profile)?;
    let mut identity = account.identity.clone();
    identity.encryption_key_id = Some(BrowserKeyId::generate());
    let converted = Account {
        instance: target,
        identity,
        key,
        profile,
    };
    let copied = new.open("converted", &converted, &read_script()).await?;
    steps.push(
        json!({"step":"converted to another account key","left_out":left_out,"observed":copied}),
    );
    same_account("converting the copy lost data", &seeded, &copied)?;
    ensure(
        copied["engine"] == first["engine"],
        "the converted copy reads a different identity",
    )?;
    proxy.network.shutdown().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens one fresh profile in two real cores; requires explicit authorization, BROWSER_DEVTOOLS_ACCEPTANCE_CONFIG and BROWSER_UPGRADE_PREVIOUS_APP"]
async fn an_older_cores_profile_keeps_its_account_in_the_new_core() -> Result<()> {
    let config = Config::load()?;
    config.write_json(
        "upgrade-started.json",
        &json!({"v":1,"started_utc":Timestamp::now(),
            "scope":"fresh profile, two production cores, owned loopback site behind an owned proxy",
            "core_manifest_sha256":config.core_manifest_sha256}),
    )?;
    let mut steps = Vec::new();
    let outcome = exercise(&config, &mut steps).await;
    config.write_json(
        "upgrade-receipt.json",
        &json!({"v":1,"finished_utc":Timestamp::now(),"passed":outcome.is_ok(),
            "failure":outcome.as_ref().err().map(ToString::to_string),"steps":steps,
            "core_manifest_sha256":config.core_manifest_sha256}),
    )?;
    outcome
}
