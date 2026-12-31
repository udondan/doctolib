//! The operating system's credential store.
//!
//! Excluded from coverage (see `codecov.yml`), because CI has no keychain and
//! tests must never touch a developer's.

use std::sync::Arc;

use keyring_core::CredentialStore;

use super::{ENV_NO_KEYCHAIN, Keychain};
use crate::{Error, tr};

impl Keychain {
    /// Opens the system keychain unless `env` disables it.
    pub fn open(env: &impl Fn(&str) -> Option<String>) -> Result<Self, Error> {
        if env(ENV_NO_KEYCHAIN).is_some_and(|value| !value.is_empty()) {
            let reason = tr!(
                en: "{ENV_NO_KEYCHAIN} is set",
                de: "{ENV_NO_KEYCHAIN} ist gesetzt",
                fr: "{ENV_NO_KEYCHAIN} est définie",
                it: "{ENV_NO_KEYCHAIN} è impostata",
            );
            return Err(keyring_core::Error::NoStorageAccess(reason.into()).into());
        }
        Ok(Self::with_store(store()?))
    }
}

#[cfg(target_os = "macos")]
fn store() -> keyring_core::Result<Arc<CredentialStore>> {
    Ok(apple_native_keyring_store::keychain::Store::new()?)
}

#[cfg(target_os = "windows")]
fn store() -> keyring_core::Result<Arc<CredentialStore>> {
    Ok(windows_native_keyring_store::Store::new()?)
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn store() -> keyring_core::Result<Arc<CredentialStore>> {
    Ok(zbus_secret_service_keyring_store::Store::new()?)
}
