use super::super::runtime_cdp::Cdp;
use super::Result;
use cm_netstack::{ProxyAuth, ProxyConfig};
use cm_platform::ProcessIdentity;
use serde::Deserialize;
use serde_json::{Value, json};
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[path = "regional_page.rs"]
mod page;
pub(super) use page::page;

const OWNER: &str = "claude-manager/native-regional-v1";
pub(super) const SAMPLE: &str = r#"function sample() {
  const dates = new Intl.DateTimeFormat();
  const canvas=new OffscreenCanvas(128,64),context=canvas.getContext('2d');
  if(!context)throw Error('Canvas unavailable');
  context.fillStyle='#ccddee';context.fillRect(0,0,128,64);
  context.fillStyle='#de3487';context.fillRect(17,31,71,19);
  const pixels=context.getImageData(0,0,128,64).data;
  if(pixels.length!==128*64*4)throw Error('Unexpected Canvas size');
  let hash=0x811c9dc5;
  for(const byte of pixels)hash=Math.imul(hash^byte,0x01000193)>>>0;
  return {language:navigator.language,languages:Array.from(navigator.languages),
    locale:dates.resolvedOptions().locale,timezone:dates.resolvedOptions().timeZone,
    numberLocale:new Intl.NumberFormat().resolvedOptions().locale,
    winterOffset:new Date('2026-01-15T12:34:56Z').getTimezoneOffset(),
    summerOffset:new Date('2026-07-15T12:34:56Z').getTimezoneOffset(),
    date:new Date('2026-01-15T12:34:56Z').toLocaleDateString(),
    number:(1234567.89).toLocaleString(),secure:isSecureContext,
    canvasFingerprint:hash.toString(16).padStart(8,'0')};
}"#;

pub(super) fn ensure(condition: bool, message: &str) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(io::Error::other(message).into())
    }
}

fn read(path: &Path) -> Result<Vec<u8>> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let metadata = file.metadata()?;
    ensure(
        metadata.is_file()
            && metadata.nlink() == 1
            && metadata.mode() & 0o077 == 0
            && metadata.uid() == nix::unistd::geteuid().as_raw()
            && metadata.len() <= 16384,
        "expected a bounded private configuration file",
    )?;
    let mut bytes = Vec::new();
    file.take(16385).read_to_end(&mut bytes)?;
    ensure(
        bytes.len() <= 16384,
        "private configuration grew beyond its bound",
    )?;
    Ok(bytes)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Config {
    version: u8,
    pub(super) bundle: PathBuf,
    pub(super) launcher: PathBuf,
    pub(super) output: PathBuf,
    control: PathBuf,
    proxy_port: u16,
    username: String,
    password: String,
    pub(super) echo_url: String,
    pub(super) timeout_seconds: u64,
}

impl Config {
    pub(super) fn load() -> Result<Self> {
        let path = PathBuf::from(
            std::env::var_os("BROWSER_NATIVE_REGIONAL_CONFIG")
                .ok_or("private regional configuration is required")?,
        );
        let value: Self = serde_json::from_slice(&read(&path)?)?;
        let directory = fs::symlink_metadata(&value.output)?;
        let control = fs::symlink_metadata(&value.control)?;
        let marker: Value =
            serde_json::from_slice(&read(&value.output.join(".cm-native-regional.json"))?)?;
        let hex = |text: &str, size| {
            text.len() == size
                && text
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        };
        ensure(
            value.version == 1
                && value.output.is_absolute()
                && value.output.canonicalize()? == value.output
                && directory.is_dir()
                && directory.mode() & 0o077 == 0
                && directory.uid() == nix::unistd::geteuid().as_raw()
                && marker == json!({"owner":OWNER})
                && path.parent() == Some(value.output.as_path())
                && value.control.parent() == Some(value.output.as_path())
                && control.file_type().is_socket()
                && control.uid() == directory.uid()
                && control.mode() & 0o077 == 0
                && value.bundle.is_absolute()
                && value.launcher.is_absolute()
                && value.proxy_port != 0
                && hex(&value.username, 32)
                && hex(&value.password, 64)
                && (120..=1200).contains(&value.timeout_seconds)
                && matches!(
                    value.echo_url.as_str(),
                    "https://httpbingo.org/headers" | "https://httpbin.org/headers"
                ),
            "regional fixture scope is invalid",
        )?;
        Ok(value)
    }

    pub(super) fn proxy(&self) -> ProxyConfig {
        ProxyConfig {
            host: "127.0.0.1".into(),
            port: self.proxy_port,
            auth: Some(ProxyAuth {
                username: self.username.clone(),
                password: self.password.clone().into(),
            }),
        }
    }

    pub(super) fn check_active(&self) -> Result<()> {
        ensure(
            !self.output.join("regional-cancel.json").try_exists()?,
            "regional fixture was cancelled",
        )
    }

    pub(super) async fn cancelled(&self) {
        loop {
            if self.check_active().is_err() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    pub(super) async fn proxy_snapshot(&self) -> Result<Value> {
        tokio::time::timeout(Duration::from_secs(5), async {
            let mut socket = tokio::net::UnixStream::connect(&self.control).await?;
            let request = br#"{"version":1,"op":"snapshot"}"#;
            socket.write_u32(request.len() as u32).await?;
            socket.write_all(request).await?;
            let size = socket.read_u32().await? as usize;
            ensure(size > 0 && size <= 16384, "invalid proxy snapshot size")?;
            let mut bytes = vec![0; size];
            socket.read_exact(&mut bytes).await?;
            let value: Value = serde_json::from_slice(&bytes)?;
            ensure(
                value["version"] == 1 && value["ok"] == true,
                "invalid proxy snapshot response",
            )?;
            Ok(value["result"].clone())
        })
        .await?
    }

    pub(super) fn save(&self, name: &str, value: &Value) -> Result<()> {
        ensure(
            !name.contains('/') && name.ends_with(".json"),
            "invalid evidence filename",
        )?;
        let bytes = serde_json::to_vec_pretty(value)?;
        ensure(
            bytes.len() <= 1024 * 1024,
            "regional evidence exceeds its bound",
        )?;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(self.output.join(name))?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        Ok(())
    }
}

pub(super) fn contexts_expression(frame_url: &str) -> Result<String> {
    Ok(r#"(async()=>{ __SAMPLE__
      const result={main:sample()};
      const bounded=p=>Promise.race([p,new Promise((_,reject)=>setTimeout(()=>reject(Error('context timeout')),12000))]);
      const frame=document.createElement('iframe'); frame.src=__FRAME__;
      try { await bounded(new Promise((resolve,reject)=>{frame.onload=resolve;frame.onerror=reject;document.body.append(frame)}));
        result.iframe=frame.contentWindow.eval('('+sample.toString()+')()');
      } finally { frame.remove(); }
      const run=async shared=>{
        const source=sample.toString()+';'+(shared?
          'onconnect=e=>{const p=e.ports[0];p.onmessage=()=>p.postMessage(sample());p.start()};':
          'onmessage=()=>postMessage(sample());');
        const url=URL.createObjectURL(new Blob([source],{type:'text/javascript'}));
        const worker=shared?new SharedWorker(url):new Worker(url), port=shared?worker.port:worker;
        try { return await bounded(new Promise((resolve,reject)=>{worker.onerror=()=>reject(Error('worker failed'));
          port.onmessage=e=>resolve(e.data);if(shared)port.start();port.postMessage(null)}));
        } finally { if(shared)port.close();else worker.terminate();URL.revokeObjectURL(url); }
      };
      result.dedicatedWorker=await run(false);result.sharedWorker=await run(true);return result;
    })()"#.replace("__SAMPLE__", SAMPLE).replace("__FRAME__", &serde_json::to_string(frame_url)?))
}

pub(super) async fn service_worker(cdp: &mut Cdp, session: &str, nonce: &str) -> Result<Value> {
    use base64::Engine;
    let scope = format!("https://example.com/__cm_regional_{nonce}/");
    let script = format!("{scope}worker.js");
    let body = format!(
        "{SAMPLE}\nself.addEventListener('install',()=>self.skipWaiting());\nself.addEventListener('message',e=>e.ports[0].postMessage(sample()));"
    );
    cdp.call(
        "Fetch.enable",
        json!({"patterns":[{"urlPattern":script,"requestStage":"Request"}]}),
        None,
    )
    .await?;
    let expression = r#"(()=>{window.__cmRegionalWorker={state:'pending'};
      (async()=>{let registration;try{
        registration=await navigator.serviceWorker.register(__SCRIPT__,{scope:__SCOPE__,updateViaCache:'none'});
        const worker=registration.installing||registration.waiting||registration.active;
        if(!worker)throw Error('missing service worker');
        const deadline=Date.now()+12000;
        while(worker.state!=='activated'){if(worker.state==='redundant'||Date.now()>deadline)
          throw Error('activation failed');await new Promise(resolve=>setTimeout(resolve,50));}
        const sample=await new Promise((resolve,reject)=>{const channel=new MessageChannel();
          const timer=setTimeout(()=>{channel.port1.close();reject(Error('message timeout'))},12000);
          channel.port1.onmessage=e=>{clearTimeout(timer);channel.port1.close();resolve(e.data)};
          worker.postMessage(null,[channel.port2]);});
        const unregistered=await registration.unregister();registration=null;
        window.__cmRegionalWorker={state:'done',sample,unregistered};
      }catch(error){if(registration)await registration.unregister();
        window.__cmRegionalWorker={state:'failed',error:error.name}}})();return true})()"#
        .replace("__SCRIPT__", &serde_json::to_string(&script)?).replace("__SCOPE__", &serde_json::to_string(&scope)?);
    let mut interceptions = 0;
    let outcome: Result<Value> = async {
        cdp.evaluate(session, &expression).await?;
        tokio::time::timeout(Duration::from_secs(35), async {
            loop {
                let state = cdp.evaluate(session, "window.__cmRegionalWorker").await?;
                while let Some(event) = cdp.take_event("Fetch.requestPaused") {
                    ensure(event["sessionId"].is_null() && event["params"]["request"]["url"] == script
                        && event["params"]["request"]["method"] == "GET" && interceptions == 0,
                        "unexpected service worker interception")?;
                    cdp.call("Fetch.fulfillRequest", json!({"requestId":event["params"]["requestId"],
                        "responseCode":200,"responseHeaders":[{"name":"Content-Type","value":"application/javascript"},
                        {"name":"Cache-Control","value":"no-store"}],
                        "body":base64::engine::general_purpose::STANDARD.encode(body.as_bytes())}), None).await?;
                    interceptions += 1;
                }
                match state["state"].as_str() {
                    Some("done") => { ensure(interceptions == 1 && state["unregistered"] == true,
                        "service worker source or unregister was not verified")?; return Ok(state); }
                    Some("failed") => return Err(io::Error::other("service worker registration or sampling failed").into()),
                    _ => tokio::time::sleep(Duration::from_millis(50)).await,
                }
            }
        }).await?
    }.await;
    let disabled = cdp.call("Fetch.disable", json!({}), None).await;
    disabled?;
    outcome
}

pub(super) async fn echo(cdp: &mut Cdp, session: &str, url: &str) -> Result<Value> {
    let expression = r#"(async()=>{const response=await fetch(__URL__,{cache:'no-store',credentials:'omit',
      redirect:'error',signal:AbortSignal.timeout(15000)});const text=await response.text();
      if(text.length>65536)throw Error('echo response too large');const value=JSON.parse(text);
      const entries=Object.entries(value.headers||{}).filter(([key])=>key.toLowerCase()==='accept-language');
      return {status:response.status,url:response.url,header:entries.length===1?entries[0][1]:null,
        automaticBrowserHeader:true};})()"#.replace("__URL__", &serde_json::to_string(url)?);
    Ok(cdp.evaluate(session, &expression).await?)
}

pub(super) async fn geolocation(cdp: &mut Cdp, session: &str) -> Result<Value> {
    Ok(cdp.evaluate(session, r#"(async()=>{const permission=await navigator.permissions.query({name:'geolocation'});
      const result=await new Promise(resolve=>navigator.geolocation.getCurrentPosition(
        p=>resolve({ok:true,latitude:p.coords.latitude,longitude:p.coords.longitude,accuracy:p.coords.accuracy}),
        e=>resolve({ok:false,code:e.code}),{timeout:8000,maximumAge:0,enableHighAccuracy:false}));
      return {permission:permission.state,...result};})()"#).await?)
}

pub(super) async fn permission(cdp: &mut Cdp, value: &str) -> Result<()> {
    ensure(
        matches!(value, "granted" | "denied"),
        "invalid test permission",
    )?;
    cdp.call(
        "Browser.setPermission",
        json!({"permission":{"name":"geolocation"},
        "setting":value,"origin":"https://example.com"}),
        None,
    )
    .await?;
    Ok(())
}

pub(super) async fn processes(cdp: &mut Cdp) -> Result<Vec<ProcessIdentity>> {
    let value = cdp
        .call("SystemInfo.getProcessInfo", json!({}), None)
        .await?;
    let rows = value["processInfo"]
        .as_array()
        .filter(|rows| !rows.is_empty() && rows.len() <= 64)
        .ok_or("missing or excessive real Core processes")?;
    let mut result = Vec::new();
    let mut main = false;
    for row in rows {
        let pid = row["id"]
            .as_u64()
            .and_then(|pid| u32::try_from(pid).ok())
            .ok_or("invalid Core PID")?;
        if let Some(identity) = ProcessIdentity::of(pid)? {
            main |= row["type"] == "browser";
            result.push(identity);
        }
    }
    ensure(main, "real Core main process missing")?;
    Ok(result)
}

pub(super) async fn stopped(identities: &[ProcessIdentity]) -> Result<bool> {
    for _ in 0..150 {
        let mut running = false;
        for identity in identities {
            running |= ProcessIdentity::of(identity.pid)?
                .is_some_and(|current| current.is_same_process(identity));
        }
        if !running {
            return Ok(true);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Ok(false)
}
