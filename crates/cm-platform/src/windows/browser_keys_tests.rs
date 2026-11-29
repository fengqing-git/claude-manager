//! The ignored test writes to the real Windows Credential Manager, under a namespace made fresh
//! for each run and removed before it ends. It needs an interactive logon: an SSH network logon
//! has no credential store and fails with ERROR_NO_SUCH_LOGON_SESSION. In the desktop session:
//!
//! ```text
//! cm_platform-<hash>.exe --ignored --exact --test-threads=1 \
//!     windows::secrets::browser_keys::tests::persistent_keys_are_exclusive_across_stores
//! ```

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

use windows_sys::Win32::Security::Credentials::{CREDENTIALW, CredEnumerateW, CredFree};

use super::*;
use crate::secrets::{KeychainStore, MemoryStore, SecretStore};

fn exercise(store: &dyn SecretStore) {
    let first = BrowserKeyId::generate();
    let other = BrowserKeyId::generate();
    let key = BrowserEncryptionKey::from_bytes([17; 32]);
    let different = BrowserEncryptionKey::from_bytes([29; 32]);
    assert!(store.browser_key(first).unwrap().is_none());
    store.insert_browser_key(first, &key).unwrap();
    assert!(matches!(
        store.insert_browser_key(first, &different),
        Err(SecretError::BrowserKeyExists)
    ));
    store.insert_browser_key(other, &key).unwrap();
    store.delete_browser_key(first).unwrap();
    store.delete_browser_key(first).unwrap();
    assert!(store.browser_key(first).unwrap().is_none());
    assert_eq!(
        store.browser_key(other).unwrap().unwrap().as_bytes(),
        key.as_bytes()
    );
    assert!(
        !store
            .delete_browser_key_if(other, &|stored| stored.as_bytes() == different.as_bytes())
            .unwrap(),
        "a key this caller does not own must survive"
    );
    assert_eq!(
        store.browser_key(other).unwrap().unwrap().as_bytes(),
        key.as_bytes()
    );
    assert!(
        store
            .delete_browser_key_if(other, &|stored| stored.as_bytes() == key.as_bytes())
            .unwrap()
    );
    assert!(store.browser_key(other).unwrap().is_none());
    assert!(store.delete_browser_key_if(other, &|_| false).unwrap());
}

#[test]
fn memory_keys_are_exclusive_and_deletion_is_scoped() {
    exercise(&MemoryStore::new());
}

#[test]
fn the_lock_serializes_one_key_across_threads() {
    let service = format!("cm-browser-lock-test-{}", BrowserKeyId::generate());
    let id = BrowserKeyId::generate();
    let holders = Arc::new(AtomicUsize::new(0));
    let barrier = Arc::new(Barrier::new(8));
    let threads: Vec<_> = (0..8)
        .map(|_| {
            let (service, holders, barrier) =
                (service.clone(), Arc::clone(&holders), Arc::clone(&barrier));
            std::thread::spawn(move || {
                barrier.wait();
                for _ in 0..20 {
                    let _guard = Lock::acquire(&service, id).unwrap();
                    assert_eq!(holders.fetch_add(1, Ordering::SeqCst), 0);
                    std::thread::yield_now();
                    holders.fetch_sub(1, Ordering::SeqCst);
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
}

#[test]
fn the_lock_recovers_after_a_holder_died() {
    let service = format!("cm-browser-lock-test-{}", BrowserKeyId::generate());
    let id = BrowserKeyId::generate();
    let holder = service.clone();
    std::thread::spawn(move || std::mem::forget(Lock::acquire(&holder, id).unwrap()))
        .join()
        .unwrap();
    let started = Instant::now();
    drop(Lock::acquire(&service, id).unwrap());
    assert!(started.elapsed() < Duration::from_secs(4));
}

#[test]
fn the_lock_rejects_invalid_namespaces_without_creating_anything() {
    let id = BrowserKeyId::generate();
    assert!(Lock::acquire("", id).is_err());
    assert!(Lock::acquire("app\0other", id).is_err());
    assert!(Lock::acquire(&"a".repeat(256), id).is_err());
}

/// Account names stored in `namespace`, so a run can sweep and prove it left nothing behind.
fn stored_under(namespace: &str) -> io::Result<Vec<String>> {
    let filter = wide(OsStr::new(&format!("{namespace}/*")))?;
    let mut count = 0;
    let mut found: *mut *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: filter is NUL terminated and both outputs are writable for this call.
    if unsafe { CredEnumerateW(filter.as_ptr(), 0, &mut count, &mut found) } == 0 {
        let error = io::Error::last_os_error();
        return if is_not_found(&error) {
            Ok(Vec::new())
        } else {
            Err(error)
        };
    }
    // SAFETY: CredEnumerateW returned `count` valid credentials that stay allocated until freed.
    let targets = unsafe {
        std::slice::from_raw_parts(found, count as usize)
            .iter()
            .map(|credential| {
                let target = (**credential).TargetName;
                let length = (0..).take_while(|&at| *target.add(at) != 0).count();
                String::from_utf16_lossy(std::slice::from_raw_parts(target, length))
            })
            .collect::<Vec<_>>()
    };
    // SAFETY: this is the list CredEnumerateW allocated; it is freed once.
    unsafe { CredFree(found.cast()) };
    let prefix = format!("{namespace}/");
    Ok(targets
        .iter()
        .filter_map(|target| target.strip_prefix(&prefix))
        .map(str::to_owned)
        .collect())
}

struct Sweep(String);

impl Drop for Sweep {
    fn drop(&mut self) {
        for account in stored_under(&self.0).unwrap_or_default() {
            let _ = delete_generic_password(&self.0, &account);
        }
    }
}

#[test]
#[ignore = "writes only a unique test namespace in Windows Credential Manager"]
fn persistent_keys_are_exclusive_across_stores() {
    let namespace = format!("cm-browser-copy-test-{}", BrowserKeyId::generate());
    let first = BrowserKeyId::generate();
    let racing = BrowserKeyId::generate();
    let sweep = Sweep(namespace.clone());

    exercise(&KeychainStore::new(&namespace));
    assert!(stored_under(&namespace).unwrap().is_empty());

    let key = BrowserEncryptionKey::from_bytes([41; 32]);
    let store = KeychainStore::new(&namespace);
    store.insert_browser_key(first, &key).unwrap();
    assert_eq!(
        stored_under(&namespace).unwrap(),
        [format!("browser-key:{first}")]
    );
    let reopened = KeychainStore::new(&namespace);
    assert_eq!(
        reopened.browser_key(first).unwrap().unwrap().as_bytes(),
        key.as_bytes()
    );
    assert!(
        KeychainStore::new(format!("{namespace}-other"))
            .browser_key(first)
            .unwrap()
            .is_none(),
        "another namespace must not see this key"
    );
    reopened.delete_browser_key(first).unwrap();

    let barrier = Arc::new(Barrier::new(8));
    let created = Arc::new(AtomicUsize::new(0));
    let threads: Vec<_> = (0..8_u8)
        .map(|index| {
            let (namespace, barrier, created) = (
                namespace.clone(),
                Arc::clone(&barrier),
                Arc::clone(&created),
            );
            std::thread::spawn(move || {
                let store = KeychainStore::new(namespace);
                let key = BrowserEncryptionKey::from_bytes([index; 32]);
                barrier.wait();
                match store.insert_browser_key(racing, &key) {
                    Ok(()) => {
                        created.fetch_add(1, Ordering::SeqCst);
                    }
                    Err(SecretError::BrowserKeyExists) => {}
                    Err(error) => panic!("{error}"),
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
    assert_eq!(created.load(Ordering::SeqCst), 1, "exactly one insert wins");
    assert!(
        !store.delete_browser_key_if(racing, &|_| false).unwrap(),
        "the losing owner check must keep the key"
    );
    assert!(store.browser_key(racing).unwrap().is_some());
    assert!(store.delete_browser_key_if(racing, &|_| true).unwrap());

    assert!(
        stored_under(&namespace).unwrap().is_empty(),
        "the run left a credential"
    );
    drop(sweep);
}
