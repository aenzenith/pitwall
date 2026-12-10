//! An account's password or refresh token in the system's keyring (Keychain, Credential Manager,
//! Secret Service): service `Pitwall Mail`, user = the account's id. Never anywhere else.

use std::sync::{Arc, Mutex};

use keyring_core::api::CredentialStore;
use keyring_core::{Entry, Error};

use super::Problem;

const SERVICE: &str = "Pitwall Mail";

/// The system's store, made once it is first needed; one that couldn't be reached (no Secret
/// Service running yet) is asked again next time. It is Posta's own: keyring-core's default store
/// stays unset for the rest of the app. Tests get keyring-core's mock store and never touch the
/// user's keyring.
fn store() -> Result<Arc<CredentialStore>, Problem> {
    static STORE: Mutex<Option<Arc<CredentialStore>>> = Mutex::new(None);
    let mut held = STORE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(store) = held.as_ref() {
        return Ok(store.clone());
    }
    let store = system_store()?;
    *held = Some(store.clone());
    Ok(store)
}

#[cfg(test)]
fn system_store() -> Result<Arc<CredentialStore>, Problem> {
    Ok(keyring_core::mock::Store::new().map_err(|_| Problem::Keyring)?)
}

#[cfg(all(not(test), target_os = "macos"))]
fn system_store() -> Result<Arc<CredentialStore>, Problem> {
    Ok(apple_native_keyring_store::keychain::Store::new().map_err(|_| Problem::Keyring)?)
}

#[cfg(all(not(test), windows))]
fn system_store() -> Result<Arc<CredentialStore>, Problem> {
    Ok(windows_native_keyring_store::Store::new().map_err(|_| Problem::Keyring)?)
}

#[cfg(all(not(test), target_os = "linux"))]
fn system_store() -> Result<Arc<CredentialStore>, Problem> {
    Ok(zbus_secret_service_keyring_store::Store::new().map_err(|_| Problem::Keyring)?)
}

#[cfg(all(not(test), not(any(target_os = "macos", windows, target_os = "linux"))))]
fn system_store() -> Result<Arc<CredentialStore>, Problem> {
    Err(Problem::Keyring)
}

fn entry(account: &str) -> Result<Entry, Problem> {
    if account.trim().is_empty() {
        return Err(Problem::Refused);
    }
    Entry::new_in_store(&store()?, SERVICE, account).map_err(|_| Problem::Keyring)
}

pub fn put(account: &str, secret: &str) -> Result<(), Problem> {
    entry(account)?.set_password(secret).map_err(|_| Problem::Keyring)
}

pub fn get(account: &str) -> Result<Option<String>, Problem> {
    match entry(account)?.get_password() {
        Ok(secret) => Ok(Some(secret)),
        Err(Error::NoEntry) => Ok(None),
        Err(_) => Err(Problem::Keyring),
    }
}

/// Deletes the item; one that isn't there is no failure.
pub fn forget(account: &str) -> Result<(), Problem> {
    match entry(account)?.delete_credential() {
        Ok(()) | Err(Error::NoEntry) => Ok(()),
        Err(_) => Err(Problem::Keyring),
    }
}
