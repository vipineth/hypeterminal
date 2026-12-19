//! Where the agent key lives between launches: the macOS Keychain, never a file. Tests and the
//! `verify` profile use an in-memory store so they never touch (or prompt for) the real Keychain.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use zeroize::Zeroizing;

/// Keychain service name for agent keys. The entry name is `"<network>:<account address>"`.
pub const SERVICE: &str = "HypeTerminal agent key";

pub trait SecretStore: Send + Sync {
    /// Whether the connection dialog can promise the key is kept in Keychain.
    fn uses_keychain(&self) -> bool {
        false
    }

    fn save(&self, entry: &str, secret: &str) -> Result<(), String>;
    /// `Ok(None)` when there is no such entry.
    fn load(&self, entry: &str) -> Result<Option<Zeroizing<String>>, String>;
    /// Removing a missing entry succeeds.
    fn delete(&self, entry: &str) -> Result<(), String>;
}

/// The Keychain for the real app, memory for tests and `HT_PROFILE=verify`. `HT_KEYSTORE=memory`
/// forces memory.
pub fn for_this_launch() -> Arc<dyn SecretStore> {
    let memory = std::env::var("HT_KEYSTORE").as_deref() == Ok("memory")
        || std::env::var("HT_PROFILE").as_deref() == Ok("verify");
    if memory {
        Arc::new(MemoryStore::default())
    } else {
        keychain()
    }
}

#[cfg(target_os = "macos")]
fn keychain() -> Arc<dyn SecretStore> {
    Arc::new(Keychain)
}

/// No secure store outside macOS yet: keys last until the app quits.
#[cfg(not(target_os = "macos"))]
fn keychain() -> Arc<dyn SecretStore> {
    Arc::new(MemoryStore::default())
}

#[derive(Default)]
pub struct MemoryStore {
    entries: Mutex<HashMap<String, Zeroizing<String>>>,
}

impl MemoryStore {
    fn entries(&self) -> std::sync::MutexGuard<'_, HashMap<String, Zeroizing<String>>> {
        self.entries
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }
}

impl SecretStore for MemoryStore {
    fn save(&self, entry: &str, secret: &str) -> Result<(), String> {
        self.entries()
            .insert(entry.to_owned(), Zeroizing::new(secret.to_owned()));
        Ok(())
    }

    fn load(&self, entry: &str) -> Result<Option<Zeroizing<String>>, String> {
        Ok(self.entries().get(entry).cloned())
    }

    fn delete(&self, entry: &str) -> Result<(), String> {
        self.entries().remove(entry);
        Ok(())
    }
}

/// A generic password item in the login keychain.
#[cfg(target_os = "macos")]
pub struct Keychain;

#[cfg(target_os = "macos")]
impl SecretStore for Keychain {
    fn uses_keychain(&self) -> bool {
        true
    }

    fn save(&self, entry: &str, secret: &str) -> Result<(), String> {
        security_framework::passwords::set_generic_password(SERVICE, entry, secret.as_bytes())
            .map_err(|error| format!("Keychain: {error}"))
    }

    fn load(&self, entry: &str) -> Result<Option<Zeroizing<String>>, String> {
        match security_framework::passwords::get_generic_password(SERVICE, entry) {
            Ok(bytes) => {
                let bytes = Zeroizing::new(bytes);
                std::str::from_utf8(&bytes)
                    .map(|text| Some(Zeroizing::new(text.to_owned())))
                    .map_err(|_| "Keychain: the saved key is not text".to_owned())
            }
            Err(error) if error.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(None),
            Err(error) => Err(format!("Keychain: {error}")),
        }
    }

    fn delete(&self, entry: &str) -> Result<(), String> {
        match security_framework::passwords::delete_generic_password(SERVICE, entry) {
            Err(error) if error.code() != ERR_SEC_ITEM_NOT_FOUND => {
                Err(format!("Keychain: {error}"))
            }
            _ => Ok(()),
        }
    }
}

/// `errSecItemNotFound`.
#[cfg(target_os = "macos")]
const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_store_round_trips_and_deletes() {
        let store = MemoryStore::default();
        assert_eq!(store.load("testnet:0xabc").unwrap(), None);
        store.save("testnet:0xabc", "0xsecret").unwrap();
        assert_eq!(
            store
                .load("testnet:0xabc")
                .unwrap()
                .as_deref()
                .map(String::as_str),
            Some("0xsecret")
        );
        assert_eq!(store.load("mainnet:0xabc").unwrap(), None, "per network");
        store.delete("testnet:0xabc").unwrap();
        store.delete("testnet:0xabc").unwrap();
        assert_eq!(store.load("testnet:0xabc").unwrap(), None);
    }

    /// The real login keychain, with a throwaway entry it deletes again. Ignored so plain
    /// `cargo test` never touches it; `verify.sh --live` runs it.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore]
    fn live_keychain_round_trip() {
        let entry = format!("test:{}", std::process::id());
        let store = Keychain;
        store.save(&entry, "0xnot-a-real-key").unwrap();
        assert_eq!(
            store.load(&entry).unwrap().as_deref().map(String::as_str),
            Some("0xnot-a-real-key")
        );
        store.delete(&entry).unwrap();
        assert_eq!(store.load(&entry).unwrap(), None);
    }
}
