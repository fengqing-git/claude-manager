use super::super::super::runtime_cdp::Cdp;
use super::super::Result;
use super::super::protocol::ensure;
use super::assets::{Assets, sha256};
use super::fetch::{Interceptor, begin};
use serde_json::{Value, json};

pub(super) fn script(assets: &Assets, options: &Value) -> Result<Vec<u8>> {
    Ok(format!(
        r#"const sample={};
      self.addEventListener('install',event=>event.waitUntil(self.skipWaiting()));
      self.addEventListener('activate',event=>event.waitUntil(self.clients.claim()));
      self.addEventListener('message',event=>{{
        if(event.data!=='cm-fingerprint' || event.ports.length!==1)return;
        const port=event.ports[0];
        event.waitUntil(sample({}).then(value=>port.postMessage({{ok:true,value}}),
            ()=>port.postMessage({{ok:false}})).finally(()=>port.close()));
      }});"#,
        assets.sample,
        serde_json::to_string(options)?
    )
    .into_bytes())
}

pub(super) async fn run(
    cdp: &mut Cdp,
    session: &str,
    interceptor: &mut Interceptor,
    assets: &Assets,
    nonce: &str,
    script_body: &[u8],
) -> Result<(Value, Value)> {
    let scope = format!("https://example.com/__cm_fingerprint/{nonce}/");
    let script = format!("{scope}worker.js");
    let expression = r#"(async()=>{let registration;
      try {
        registration=await navigator.serviceWorker.register(__SCRIPT__,{scope:__SCOPE__,updateViaCache:'none'});
        const worker=registration.installing||registration.waiting||registration.active;
        if(!worker)throw Error('ServiceWorker missing');
        const activationDeadline=Date.now()+15000;
        while(worker.state!=='activated'){
          if(worker.state==='redundant'||Date.now()>activationDeadline)throw Error('ServiceWorker activation failed');
          await new Promise(resolve=>setTimeout(resolve,50));
        }
        const value=await new Promise((resolve,reject)=>{
          const channel=new MessageChannel();
          const timer=setTimeout(()=>{channel.port1.close();reject(Error('ServiceWorker message timeout'))},60000);
          channel.port1.onmessage=event=>{clearTimeout(timer);channel.port1.close();
            if(event.data.ok)resolve(event.data.value);else reject(Error('ServiceWorker sample failed'));};
          worker.postMessage('cm-fingerprint',[channel.port2]);
        });
        const unregistered=await registration.unregister();registration=null;
        return {sample:value,activated:true,unregistered};
      } finally {if(registration)await registration.unregister();}
    })()"#.replace("__SCRIPT__", &serde_json::to_string(&script)?)
        .replace("__SCOPE__", &serde_json::to_string(&scope)?);
    begin(cdp, session, &expression).await?;
    let result = interceptor.poll(cdp, session).await?;
    ensure(
        result["activated"] == true
            && result["unregistered"] == true
            && interceptor.count(&script) == 1,
        "real ServiceWorker activation, exact source, or unregister failed",
    )?;
    let proof = json!({"version":1,"nonce":nonce,"scope":scope,"script":script,"fulfilledRequests":1,
        "activated":true,"unregistered":true,"privateSampleSha256":assets.sample_sha256,
        "scriptSha256":sha256(script_body)});
    Ok((result["sample"].clone(), proof))
}
