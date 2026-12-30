//! The sign-in in the keychain of the operating system (macOS Keychain,
//! Windows Credential Manager, Secret Service on Linux). Never in a file.

mod platform;

use std::fmt;
use std::sync::Arc;

use keyring_core::{CredentialStore, Entry};
use secrecy::{ExposeSecret as _, SecretString};

use crate::Error;

/// The variable that turns the keychain off.
pub const ENV_NO_KEYCHAIN: &str = "DOCTOLIB_NO_KEYCHAIN";

const SERVICE: &str = "doctolib";
const ACCOUNT: &str = "session";

/// Where the sign-in is stored.
#[derive(Clone)]
pub struct Keychain {
    store: Arc<CredentialStore>,
}

impl fmt::Debug for Keychain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Keychain")
            .field("store", &self.store.vendor())
            .finish()
    }
}

impl Keychain {
    /// The sign-in in the given store, like a mock store in tests.
    pub fn with_store(store: Arc<CredentialStore>) -> Self {
        Self { store }
    }

    fn entry(&self) -> Result<Entry, Error> {
        Ok(self.store.build(SERVICE, ACCOUNT, None)?)
    }

    /// The stored sign-in.
    pub fn get(&self) -> Result<Option<SecretString>, Error> {
        match self.entry()?.get_password() {
            Ok(secret) => Ok(Some(secret.into())),
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// Stores the sign-in, replacing an earlier one.
    pub fn set(&self, secret: &SecretString) -> Result<(), Error> {
        Ok(self.entry()?.set_password(secret.expose_secret())?)
    }

    /// Removes the sign-in. `false` if there was none.
    pub fn delete(&self) -> Result<bool, Error> {
        match self.entry()?.delete_credential() {
            Ok(()) => Ok(true),
            Err(keyring_core::Error::NoEntry) => Ok(false),
            Err(error) => Err(error.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use keyring_core::mock;

    use super::*;

    fn fail_next(keychain: &Keychain) {
        let entry = keychain.entry().unwrap();
        let cred = entry.as_any().downcast_ref::<mock::Cred>().unwrap();
        cred.set_error(keyring_core::Error::PlatformFailure("broken".into()));
    }

    #[test]
    fn stores_the_sign_in() {
        let keychain = Keychain::with_store(mock::Store::new().unwrap());
        assert!(format!("{keychain:?}").contains("Mock store"));
        assert!(keychain.get().unwrap().is_none());
        assert!(!keychain.delete().unwrap());
        keychain.set(&"secret".into()).unwrap();
        assert_eq!(keychain.get().unwrap().unwrap().expose_secret(), "secret");
        assert!(keychain.delete().unwrap());
        assert!(keychain.get().unwrap().is_none());
    }

    #[test]
    fn reports_failures() {
        let keychain = Keychain::with_store(mock::Store::new().unwrap());
        fail_next(&keychain);
        assert_eq!(keychain.get().unwrap_err().status(), "keychain_error");
        fail_next(&keychain);
        assert!(keychain.set(&"secret".into()).is_err());
        fail_next(&keychain);
        assert!(keychain.delete().is_err());
    }
}
