use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_model::BrowserLocalServiceTarget;
use cm_store::BrowserLocalServiceRecord;
use serde_json::{Value, json};

use super::driver::Participant;
use super::server::Server;
use super::{Config, LocalServices, Result, ensure};

pub(super) async fn permit(
    service: &LocalServices,
    account: &Participant,
    port: u16,
    enabled: bool,
) -> Result<()> {
    service
        .set(BrowserLocalServiceRecord {
            instance: account.id,
            target: BrowserLocalServiceTarget::Host,
            port,
            enabled,
        })
        .await?;
    Ok(())
}

pub(super) async fn exercise(
    config: &Config,
    service: &LocalServices,
    host: &Server,
    public: &Server,
    first: &mut Participant,
    second: &mut Participant,
) -> Result<Value> {
    let a_url = host.url(&first.nonce, "");
    let b_url = host.url(&second.nonce, "");
    first.navigate(config, "host-initial", &a_url).await?;
    first.script(config, "storage-a", &bind(r#"
      const n=$NONCE;if(localStorage.getItem('cm-local-service-fixture')!==null)throw Error('profile not fresh');
      localStorage.setItem('cm-local-service-fixture',n);
    "#, host, first)?).await?;
    let before = host.connections();
    second
        .denied_navigation(config, "unpermitted-account", &b_url)
        .await?;
    ensure(
        host.connections() == before,
        "an account without a grant contacted the host service",
    )?;
    permit(service, second, host.port, true).await?;
    second.navigate(config, "host-permitted", &b_url).await?;
    second.script(config, "storage-b", &bind(r#"
      const n=$NONCE;if(localStorage.getItem('cm-local-service-fixture')!==null)throw Error('cross-account storage');
      localStorage.setItem('cm-local-service-fixture',n);
    "#, host, second)?).await?;
    first.reject_foreign_target(config, &second.target).await?;
    second.reject_foreign_target(config, &first.target).await?;
    first
        .navigate(
            config,
            "public-owned-origin",
            &public.public_url(&first.nonce, ""),
        )
        .await?;
    let before = host.connections();
    let external_denials = super::denials::exercise(config, host, first).await?;
    first
        .denied_navigation(
            config,
            "foreign-redirect",
            &public.public_url(&first.nonce, "redirect"),
        )
        .await?;
    ensure(
        host.connections() == before && host.hits("/touch") == 0,
        "an external redirect reached a host service",
    )?;
    first
        .navigate(config, "explicit-public-to-local", &a_url)
        .await?;
    first.script(config, "storage-a-remains-own", &bind(r#"
      if(localStorage.getItem('cm-local-service-fixture')!==$NONCE)throw Error('profile storage changed');
    "#, host, first)?).await?;
    cross_port_cache(config, service, host, public, first).await?;
    setup(config, host, first, "setup-before-offline").await?;
    offline(config, first, "offline-on", true).await?;
    first
        .navigate(
            config,
            "sw-offline-navigation",
            &host.url(&first.nonce, "offline"),
        )
        .await?;
    first
        .script(
            config,
            "offline-cache-read",
            &bind(
                r#"
      const cache=await caches.open('cm-'+$NONCE);const r=await cache.match($BASE+'held');
      if(!r||await r.text()!==$NONCE)throw Error('offline cache failed');
    "#,
                host,
                first,
            )?,
        )
        .await?;
    let first_image = first.image(config, "offline-positive").await?;
    offline(config, first, "offline-off", false).await?;
    setup(config, host, first, "setup-for-revoke").await?;
    setup(config, host, second, "setup-other-account").await?;
    prepare_paused_bodies(config, host, first).await?;
    sw_reenable(config, service, host, first).await?;
    first.script(config, "old-paused-bodies-remain-denied-after-reenable", &bind(r#"
      const n=$NONCE,base=$BASE;
      for(const reader of cmBodyReaders){try{await reader.read();}catch(e){if(e.name==='AbortError'||e.name==='TypeError')continue;throw e;}throw Error('unread body bytes survived policy change');}
      const fresh=await cmHeldCache.match(base+'body-held');const reader=fresh.body.getReader();const part=await reader.read();
      if(part.done||!new TextDecoder().decode(part.value).startsWith('cache:'+n))throw Error('new cache body failed');
      await reader.cancel();
    "#, host, first)?).await?;
    setup(config, host, first, "setup-after-reenable-race").await?;
    first.script(config, "queue-synthetic-response", &bind(r#"
      const n=$NONCE;window.cmPendingStarted=false;
      navigator.serviceWorker.addEventListener('message',e=>{if(e.data==='pending:'+n)window.cmPendingStarted=true;});
      window.cmPendingFetch=fetch($BASE+'delayed').then(r=>r.text()).then(()=> 'allowed',()=> 'denied');
      const end=Date.now()+5000;while(!window.cmPendingStarted&&Date.now()<end)await new Promise(r=>setTimeout(r,20));
      if(!window.cmPendingStarted)throw Error('no real pending SW event');
    "#, host, first)?).await?;
    permit(service, first, host.port, false).await?;
    let revoked_connections = host.connections();
    first.script(config, "revoke-held-cache-memory-worker-and-stream", &bind(r#"
      const n=$NONCE,base=$BASE;
      navigator.serviceWorker.controller.postMessage('release:'+n);
      if(await window.cmPendingFetch!=='denied')throw Error('queued synthetic response survived revocation');
      const expectDenied=async f=>{try{await f();}catch{return;}throw Error('revoked API succeeded');};
      await expectDenied(()=>window.cmHeldCache.match(base+'held'));
      await expectDenied(()=>caches.match(base+'held'));
      await expectDenied(()=>fetch(base+'offline'));
      await new Promise((ok,bad)=>{const i=new Image();i.onerror=ok;i.onload=()=>bad(Error('memory cache bypass'));i.src=base+'pixel.svg';setTimeout(()=>bad(Error('image denial timeout')),3000);});
      const message=worker=>new Promise((ok,bad)=>{worker.onmessage=e=>ok(e.data);worker.postMessage('go');setTimeout(()=>bad(Error('worker timeout')),3000);});
      if(await message(window.cmWorker)!=='denied')throw Error('dedicated worker bypass');
      if(await message(window.cmShared.port)!=='denied')throw Error('shared worker bypass');
      const end=Date.now()+5000;while(window.cmSocket.readyState!==3&&Date.now()<end)await new Promise(r=>setTimeout(r,20));
      if(window.cmSocket.readyState!==3)throw Error('revoked websocket remained open');
    "#, host, first)?).await?;
    ensure(
        host.connections() == revoked_connections,
        "a revoked account contacted the host service",
    )?;
    second.script(config, "other-account-remains-online", &bind(r#"
      const n=$NONCE;if(localStorage.getItem('cm-local-service-fixture')!==n)throw Error('other profile changed');
      if(await fetch($BASE+'asset',{cache:'no-store'}).then(r=>r.text())!==n)throw Error('other account HTTP closed');
      await new Promise((ok,bad)=>{cmSocket.onmessage=e=>e.data===n?ok():bad(Error('other websocket nonce'));cmSocket.onerror=bad;cmSocket.send(n);setTimeout(()=>bad(Error('other websocket timeout')),3000);});
    "#, host, second)?).await?;
    let second_image = second.image(config, "other-after-revoke").await?;
    offline(config, first, "revoked-offline-on", true).await?;
    first
        .denied_navigation(
            config,
            "revoked-cached-sw-navigation",
            &host.url(&first.nonce, "never-seen/offline"),
        )
        .await?;
    Ok(
        json!({"host_tcp_http_ws":true,"separate_account_grants_and_storage":true,
        "foreign_target_denied_both_directions":true,"external_fetch_image_iframe_form_ws_and_redirect_denied_before_connect":true,
        "private_cdp_explicit_public_to_local":true,"service_worker_registration_and_offline_navigation":true,
        "cache_storage_held_handle_and_memory_image_cache_revocation":true,"queued_sw_synthetic_reply_revocation":true,
        "synthetic_cache_entry_keys_enforced_after_other_port_revocation":true,
        "private_cdp_cache_entries_and_cached_body_obey_current_port_grants":true,
        "sw_pending_synthetic_and_stream_cannot_revive_after_reenable":true,
        "http_cache_and_cache_storage_unread_body_clone_and_tee_revocation":true,
        "dedicated_and_shared_workers_revocation":true,"active_ws_cancelled_other_account_ws_http_preserved":true,
        "page_images":[first_image,second_image],"host_requests":host.observed(),"host_connections":host.connections(),
        "external_request_denials":external_denials,
        "guest_vm_runtime":"not_tested_here","installed_product_wfp_etw":"not_tested_here",
        "real_external_websites":false,"provider_inference":false,"os_input":false,"pwa_os_install":false}),
    )
}

async fn prepare_paused_bodies(
    config: &Config,
    host: &Server,
    account: &mut Participant,
) -> Result<()> {
    account.script(config, "warm-owned-http-cache-body", &bind(r#"
      const n=$NONCE,b=await fetch($BASE+'body-large',{cache:'reload'}).then(r=>r.arrayBuffer());
      if(b.byteLength!==8*1024*1024||new TextDecoder().decode(b.slice(0,n.length))!==n||new TextDecoder().decode(b.slice(-n.length))!==n)throw Error('HTTP body warmup nonce');
    "#, host, account)?).await?;
    let hits = host.hits("/body-large");
    account.script(config, "pause-cache-http-body-clone-and-tee", &bind(r#"
      const n=$NONCE,base=$BASE;window.cmBodyReaders=[];
      const keep=async(response,prefix)=>{const clone=response.clone();const branches=clone.body.tee();for(const stream of [response.body,...branches]){const reader=stream.getReader();const part=await reader.read();if(part.done||part.value.byteLength>=8*1024*1024||!new TextDecoder().decode(part.value).startsWith(prefix))throw Error('body was not paused with unread bytes');cmBodyReaders.push(reader);}};
      const local=await fetch(base+'body-large',{cache:'only-if-cached',mode:'same-origin'});if(local.status!==200)throw Error('HTTP cache was not populated');await keep(local,n);
      await cmHeldCache.put(base+'body-held',new Response('cache:'+n+'x'.repeat(8*1024*1024)));
      await keep(await cmHeldCache.match(base+'body-held'),'cache:'+n);
    "#, host, account)?).await?;
    ensure(
        host.hits("/body-large") == hits,
        "the paused HTTP response did not come from the real HTTP cache",
    )
}

async fn sw_reenable(
    config: &Config,
    service: &LocalServices,
    host: &Server,
    account: &mut Participant,
) -> Result<()> {
    account.script(config, "queue-two-old-sw-events", &bind(r#"
      const n=$NONCE,base=$BASE;window.cmHeldKinds=new Set();
      navigator.serviceWorker.addEventListener('message',e=>{for(const kind of ['synthetic','stream'])if(e.data==='held:'+kind+':'+n)cmHeldKinds.add(kind);});
      window.cmOldFetches=['synthetic','stream'].map(kind=>fetch(base+'held-'+kind,{cache:'no-store'}).then(r=>r.text()).then(()=> 'exposed',e=>e.name==='TypeError'?'denied':'unexpected-error'));
      const end=Date.now()+5000;while(cmHeldKinds.size!==2&&Date.now()<end)await new Promise(r=>setTimeout(r,20));
      if(cmHeldKinds.size!==2)throw Error('two real SW events were not held');
    "#, host, account)?).await?;
    permit(service, account, host.port, false).await?;
    permit(service, account, host.port, true).await?;
    account.script(config, "old-sw-events-remain-denied-after-reenable", &bind(r#"
      const n=$NONCE,base=$BASE;navigator.serviceWorker.controller.postMessage('release-held:'+n);
      const results=await Promise.all(cmOldFetches);if(results.some(r=>r!=='denied'))throw Error('old SW response survived reenable');
      if(await fetch(base+'fresh',{cache:'no-store'}).then(r=>r.text())!=='fresh:'+n)throw Error('new SW request did not use the current grant');
    "#, host, account)?).await
}

async fn cross_port_cache(
    config: &Config,
    service: &LocalServices,
    host: &Server,
    other_port: &Server,
    account: &mut Participant,
) -> Result<()> {
    permit(service, account, other_port.port, true).await?;
    let cross = serde_json::to_string(&other_port.url(&account.nonce, "cross-held"))?;
    let create = bind(r#"
      const n=$NONCE,base=$BASE;window.cmCross=await caches.open('cm-cross-'+n);
      await cmCross.put(base+'same-held',new Response(n));
      await cmCross.put($CROSS,new Response('cross-'+n));
      const values=await cmCross.matchAll();if(values.length!==2||values.some(r=>r.url!==''))throw Error('synthetic cache setup');
      const bodies=await Promise.all(values.map(r=>r.text()));if(!bodies.includes(n)||!bodies.includes('cross-'+n))throw Error('cache setup body nonce');
    "#, host, account)?.replace("$CROSS", &cross);
    account
        .script(config, "synthetic-cross-port-cache-setup", &create)
        .await?;
    let names = account
        .cdp(
            config,
            "owned-cache-names",
            "CacheStorage.requestCacheNames",
            json!({"securityOrigin":format!("http://host.cm.localhost:{}",host.port)}),
            true,
        )
        .await?;
    let cache_name = format!("cm-cross-{}", account.nonce);
    let caches = names["result"]["caches"]
        .as_array()
        .ok_or_else(|| std::io::Error::other("missing private CDP cache names"))?;
    let ids: Vec<_> = caches
        .iter()
        .filter(|cache| cache["cacheName"] == cache_name)
        .filter_map(|cache| cache["cacheId"].as_str())
        .collect();
    ensure(
        ids.len() == 1,
        "the private CDP fixture cache is not unique",
    )?;
    let cache_id = ids[0].to_owned();
    let entries = account
        .cdp(
            config,
            "owned-cache-entries-before-revoke",
            "CacheStorage.requestEntries",
            json!({"cacheId":cache_id,"skipCount":0,"pageSize":10}),
            true,
        )
        .await?;
    ensure(
        entries["result"]["cacheDataEntries"]
            .as_array()
            .is_some_and(|rows| rows.len() == 2),
        "private CDP did not expose both granted fixture entries",
    )?;
    let body = account.cdp(config,"owned-cross-cache-body-before-revoke","CacheStorage.requestCachedResponse",
        json!({"cacheId":cache_id,"requestURL":other_port.url(&account.nonce,"cross-held"),"requestHeaders":[]}),true).await?;
    ensure(
        STANDARD.decode(body["result"]["response"]["body"].as_str().unwrap_or(""))?
            == format!("cross-{}", account.nonce).as_bytes(),
        "the granted private CDP cache body omitted its exact nonce",
    )?;
    permit(service, account, other_port.port, false).await?;
    let denied = bind(r#"
      const n=$NONCE,base=$BASE;
      const denied=async f=>{try{await f();}catch(e){if(e.name==='SecurityError')return;throw e;}throw Error('revoked cache key was exposed');};
      await denied(()=>cmCross.matchAll());await denied(()=>cmCross.keys());
      await denied(()=>cmCross.match($CROSS));await denied(()=>caches.match($CROSS));
      if(await cmCross.match(base+'same-held').then(r=>r.text())!==n)throw Error('still-granted cache key failed');
    "#, host, account)?.replace("$CROSS", &cross);
    account
        .script(config, "synthetic-cross-port-cache-denied", &denied)
        .await?;
    account
        .denied_cache_command(
            config,
            "mixed-cache-entries-after-revoke",
            "CacheStorage.requestEntries",
            json!({"cacheId":cache_id,"skipCount":0,"pageSize":10}),
        )
        .await?;
    account.denied_cache_command(config,"cross-cache-body-after-revoke","CacheStorage.requestCachedResponse",
        json!({"cacheId":cache_id,"requestURL":other_port.url(&account.nonce,"cross-held"),"requestHeaders":[]})).await?;
    let same = account.cdp(config,"same-cache-body-still-granted","CacheStorage.requestCachedResponse",
        json!({"cacheId":cache_id,"requestURL":host.url(&account.nonce,"same-held"),"requestHeaders":[]}),true).await?;
    ensure(
        STANDARD.decode(same["result"]["response"]["body"].as_str().unwrap_or(""))?
            == account.nonce.as_bytes(),
        "the still-granted private CDP entry became unreadable",
    )?;
    account.script(config,"owned-cross-cache-cleanup",&bind(r#"
      if(!await caches.delete('cm-cross-'+$NONCE))throw Error('owned synthetic cache cleanup failed');
    "#,host,account)?).await
}

async fn setup(
    config: &Config,
    server: &Server,
    account: &mut Participant,
    step: &str,
) -> Result<()> {
    account.script(config, step, &bind(r#"
      const n=$NONCE,base=$BASE;
      if(await fetch(base+'asset',{cache:'no-store'}).then(r=>r.text())!==n)throw Error('HTTP nonce');
      const manifest=await fetch(base+'manifest.webmanifest').then(r=>r.json());if(manifest.name!==n)throw Error('manifest nonce');
      window.cmHeldCache=await caches.open('cm-'+n);await cmHeldCache.put(base+'held',new Response(n));
      if(await cmHeldCache.match(base+'held').then(r=>r.text())!==n)throw Error('cache nonce');
      await new Promise((ok,bad)=>{const i=new Image();i.onload=ok;i.onerror=bad;i.src=base+'pixel.svg';setTimeout(()=>bad(Error('image timeout')),3000);});
      const message=worker=>new Promise((ok,bad)=>{worker.onmessage=e=>ok(e.data);worker.postMessage('go');setTimeout(()=>bad(Error('worker timeout')),3000);});
      window.cmWorker=new Worker(base+'worker.js');if(await message(cmWorker)!==n)throw Error('worker nonce');
      window.cmShared=new SharedWorker(base+'shared.js');cmShared.port.start();if(await message(cmShared.port)!==n)throw Error('shared worker nonce');
      window.cmSocket=new WebSocket(base.replace('http:','ws:')+'socket');
      await new Promise((ok,bad)=>{cmSocket.onopen=ok;cmSocket.onerror=bad;setTimeout(()=>bad(Error('socket open timeout')),3000);});
      await new Promise((ok,bad)=>{cmSocket.onmessage=e=>e.data===n?ok():bad(Error('socket nonce'));cmSocket.onerror=bad;cmSocket.send(n);setTimeout(()=>bad(Error('socket echo timeout')),3000);});
      await navigator.serviceWorker.register(base+'sw.js',{scope:base});await navigator.serviceWorker.ready;
      const end=Date.now()+5000;while(!navigator.serviceWorker.controller&&Date.now()<end)await new Promise(r=>setTimeout(r,20));
      if(!navigator.serviceWorker.controller)throw Error('no active SW controller');
    "#, server, account)?).await
}

async fn offline(
    config: &Config,
    account: &mut Participant,
    step: &str,
    offline: bool,
) -> Result<()> {
    account
        .cdp(
            config,
            step,
            "Network.emulateNetworkConditions",
            json!({"offline":offline,"latency":0,
        "downloadThroughput":-1,"uploadThroughput":-1}),
            true,
        )
        .await?;
    Ok(())
}

fn bind(source: &str, server: &Server, account: &Participant) -> Result<String> {
    Ok(source
        .replace(
            "$BASE",
            &serde_json::to_string(&server.url(&account.nonce, ""))?,
        )
        .replace("$NONCE", &serde_json::to_string(&account.nonce)?))
}
