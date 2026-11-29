use serde_json::{Value, json};

use super::super::{Result, failed};
use super::config::ensure;

pub(super) fn script(nonce: &str, setup: bool) -> Result<String> {
    let value = serde_json::to_string(nonce).map_err(|_| failed("nonce_json"))?;
    Ok(format!(
        r#"
const value={value};
if(document.body?.dataset.fixture!==value)throw new Error('wrong owned document');
const timeout=(operation,label)=>Promise.race([operation,new Promise((_,reject)=>setTimeout(()=>reject(new Error(label)),8000))]);
const db=await timeout(new Promise((resolve,reject)=>{{const request=indexedDB.open('cm-account-copy',1);request.onupgradeneeded=()=>request.result.createObjectStore('state');request.onsuccess=()=>resolve(request.result);request.onerror=()=>reject(request.error)}}),'idb_open');
if({setup}){{
 localStorage.setItem('cm-account-copy',value);sessionStorage.setItem('cm-account-copy',value);
 await timeout(new Promise((resolve,reject)=>{{const tx=db.transaction('state','readwrite');tx.objectStore('state').put(value,'nonce');tx.oncomplete=resolve;tx.onerror=()=>reject(tx.error)}}),'idb_write');
}}
const stored=await timeout(new Promise((resolve,reject)=>{{const request=db.transaction('state').objectStore('state').get('nonce');request.onsuccess=()=>resolve(request.result);request.onerror=()=>reject(request.error)}}),'idb_read');db.close();
const cookies=await timeout(fetch('check',{{cache:'no-store'}}).then(response=>response.json()),'cookie_check');
const canvas=document.createElement('canvas');canvas.width=96;canvas.height=32;const context=canvas.getContext('2d');context.fillStyle='#2369ab';context.fillRect(0,0,96,32);context.fillStyle='#ffffff';context.font='16px sans-serif';context.fillText('CM archive',3,22);
return {{nonce:value,localStorage:localStorage.getItem('cm-account-copy'),sessionStorage:sessionStorage.getItem('cm-account-copy'),indexedDB:stored,cookies,
fingerprint:{{agent:navigator.userAgent,platform:navigator.platform,language:navigator.language,languages:navigator.languages,concurrency:navigator.hardwareConcurrency,canvas:canvas.toDataURL()}}}};
"#,
        setup = if setup { "true" } else { "false" }
    ))
}

pub(super) fn verify(value: &Value, nonce: &str) -> Result<()> {
    ensure(
        value["nonce"] == nonce
            && value["localStorage"] == nonce
            && value["indexedDB"] == nonce
            && value["cookies"]["nonce"] == nonce
            && value["cookies"]["persist"] == true
            && value["cookies"]["session"] == true
            && value["fingerprint"].is_object(),
        "portable_browser_state_mismatch",
    )
}

#[test]
fn browser_state_checks_require_both_cookie_classes_and_both_databases() {
    let complete = json!({"nonce":"fixture","localStorage":"fixture","indexedDB":"fixture","cookies":{"nonce":"fixture","persist":true,"session":true},"fingerprint":{}});
    assert!(verify(&complete, "fixture").is_ok());
    for name in ["persist", "session"] {
        let mut wrong = complete.clone();
        wrong["cookies"][name] = false.into();
        assert!(verify(&wrong, "fixture").is_err());
    }
    assert!(verify(&complete, "other").is_err());
}
