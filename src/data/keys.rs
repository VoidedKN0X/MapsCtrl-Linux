// SPDX-License-Identifier: GPL-3.0-only
//! Keys kept in the keyring (gnome-keyring through org.freedesktop.secrets), the Linux
//! stand-in for the Android Keystore: the credentials key that encrypts saved API keys and
//! passwords (KeystoreCrypto.kt), the data key for what the notification checks remember
//! (DataKeyStore.kt), and the app lock's pepper and fingerprint keys (LockVault.kt).
//! Each is 32 random bytes, made the first time and never replaced.

use super::guard::{self, Secret};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use aes_gcm::aead::{Aead, KeyInit};
use base64::Engine;
use rand::RngCore;

static CACHE: Mutex<Option<HashMap<&'static str, [u8; 32]>>> = Mutex::new(None);

pub const DATA: &str = "data-key";
pub const LOCK_PEPPER: &str = "lock-pepper";
pub const LOCK_BIOMETRIC: &str = "lock-biometric";

fn label(kind: &str) -> String {
    format!("MapsCtrl {kind}")
}

/// The keyring, unlocked; None when it can't be opened within 15 s (no Secret Service, an unlock
/// prompt nobody answers), so nothing waits on it for ever.
/// Somebody is waiting for the answer in front of the screen: a keyring that says nothing (a prompt
/// nobody sees, a stuck service) is given up on after this.
const WAIT: Duration = Duration::from_secs(15);

/// One keyring request (guard.rs's one function), from any thread (the GTK main thread or a Tokio
/// worker): on a thread and runtime of its own, as the shared one may have every worker waiting on
/// the keyring. Err: it didn't answer or refused, or not in time; then nothing is known about the item.
fn ask(kind: &str, what: Secret) -> Result<Option<Vec<u8>>, ()> {
    std::thread::scope(|s| {
        s.spawn(|| {
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|_| ())?;
            rt.block_on(async { tokio::time::timeout(WAIT, guard::keyring(crate::app_id(), kind, what)).await.map_err(|_| ())? })
        })
        .join()
        .unwrap_or(Err(()))
    })
}

static GETTING: Mutex<()> = Mutex::new(());

/// The key `kind`, made (and stored) the first time when `create`. Ok(None): the keyring answered
/// and has none (or one that isn't a key). Err: it didn't answer; never taken for "none yet", as a
/// new key would take the place of the one in use.
pub fn get(kind: &'static str, create: bool) -> Result<Option<[u8; 32]>, ()> {
    // One lookup at a time: two callers at once must not each make (and store) a key.
    let _one_at_a_time = GETTING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(k) = CACHE.lock().ok().and_then(|c| c.as_ref().and_then(|m| m.get(kind).copied())) {
        return Ok(Some(k));
    }
    let key = get_or_make(create, |what| ask(kind, what), &label(kind))?;
    if let (Some(k), Ok(mut c)) = (key, CACHE.lock()) {
        c.get_or_insert_with(HashMap::new).insert(kind, k);
    }
    Ok(key)
}

fn get_or_make(create: bool, ask: impl Fn(Secret) -> Result<Option<Vec<u8>>, ()>, label: &str) -> Result<Option<[u8; 32]>, ()> {
    let read = |b: Vec<u8>| std::str::from_utf8(&b).ok().and_then(unb64).and_then(|b| <[u8; 32]>::try_from(b.as_slice()).ok());
    if let Some(b) = ask(Secret::GetKey)? {
        return Ok(read(b));
    }
    if !create {
        return Ok(None);
    }
    let mut k = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut k);
    ask(Secret::PutNew { label: label.to_string(), value: b64(&k).into_bytes() })?;
    // Only used once it's safely in the keyring.
    match ask(Secret::GetKey)?.and_then(read) {
        Some(back) if back == k => Ok(Some(k)),
        _ => Err(()),
    }
}

/// Deletes the key `kind` (turning the app lock off, fingerprint unlock off).
pub fn delete(kind: &'static str) {
    if let Ok(mut c) = CACHE.lock() {
        if let Some(m) = c.as_mut() {
            m.remove(kind);
        }
    }
    let _ = ask(kind, Secret::Delete);
}

/// AES-256-GCM with a random 12-byte nonce in front.
pub fn seal(key: &[u8; 32], plain: &[u8]) -> Vec<u8> {
    let cipher = aes_gcm::Aes256Gcm::new_from_slice(key).expect("key length");
    let mut iv = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut iv);
    let mut out = iv.to_vec();
    out.extend(cipher.encrypt(aes_gcm::Nonce::from_slice(&iv), plain).expect("encrypt"));
    out
}

pub fn open(key: &[u8; 32], data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 12 + 16 {
        return None;
    }
    let cipher = aes_gcm::Aes256Gcm::new_from_slice(key).ok()?;
    cipher.decrypt(aes_gcm::Nonce::from_slice(&data[..12]), &data[12..]).ok()
}

pub fn b64(b: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(b)
}

pub fn unb64(s: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(s).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// A keyring with one place: `up` says whether it answers.
    struct Fake {
        item: RefCell<Option<Vec<u8>>>,
        up: RefCell<Vec<bool>>,
    }

    impl Fake {
        fn ask(&self, what: Secret) -> Result<Option<Vec<u8>>, ()> {
            let mut up = self.up.borrow_mut();
            if !(if up.len() > 1 { up.remove(0) } else { up[0] }) {
                return Err(());
            }
            let mut item = self.item.borrow_mut();
            match what {
                Secret::Get | Secret::GetKey => return Ok(item.clone()),
                Secret::Put { value, .. } => *item = Some(value),
                Secret::PutNew { value, .. } => *item = Some(item.take().unwrap_or(value)),
                Secret::Delete => *item = None,
            }
            Ok(None)
        }
    }

    #[test]
    fn a_failed_read_never_makes_a_key() {
        let old = b64(&[9; 32]).into_bytes();
        // Silent for the read, back for whatever would come next: nothing comes next.
        let k = Fake { item: RefCell::new(Some(old.clone())), up: RefCell::new(vec![false, true]) };
        assert_eq!(get_or_make(true, |w| k.ask(w), "x"), Err(()));
        assert_eq!(*k.item.borrow(), Some(old.clone()));
        assert_eq!(get_or_make(true, |w| k.ask(w), "x"), Ok(Some([9; 32])));
        // Something that isn't a key isn't replaced either.
        let k = Fake { item: RefCell::new(Some(b"odd".to_vec())), up: RefCell::new(vec![true]) };
        assert_eq!(get_or_make(true, |w| k.ask(w), "x"), Ok(None));
        assert_eq!(*k.item.borrow(), Some(b"odd".to_vec()));
        // None there: one is made, once, and only used when it reads back.
        let k = Fake { item: RefCell::new(None), up: RefCell::new(vec![true]) };
        assert_eq!(get_or_make(false, |w| k.ask(w), "x"), Ok(None));
        let made = get_or_make(true, |w| k.ask(w), "x").unwrap().unwrap();
        assert_eq!(get_or_make(true, |w| k.ask(w), "x"), Ok(Some(made)));
        let k = Fake { item: RefCell::new(None), up: RefCell::new(vec![true, true, false]) };
        assert_eq!(get_or_make(true, |w| k.ask(w), "x"), Err(()));
    }
}
