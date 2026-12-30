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
const CREDENTIALS: &str = "credentials";
const DEVICE: &str = "device";

/// What the user signs in with, to fill in the page of Doctolib.
#[derive(Clone)]
pub struct Credentials {
    pub email: String,
    password: SecretString,
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials").finish_non_exhaustive()
    }
}

impl Credentials {
    pub fn new(email: String, password: String) -> Self {
        Self {
            email,
            password: password.into(),
        }
    }

    /// The password, only to fill it in.
    pub fn password(&self) -> &str {
        self.password.expose_secret()
    }
}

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

    fn entry(&self, account: &str) -> Result<Entry, Error> {
        Ok(self.store.build(SERVICE, account, None)?)
    }

    fn read(&self, account: &str) -> Result<Option<SecretString>, Error> {
        match self.entry(account)?.get_password() {
            Ok(secret) => Ok(Some(secret.into())),
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    fn remove(&self, account: &str) -> Result<bool, Error> {
        match self.entry(account)?.delete_credential() {
            Ok(()) => Ok(true),
            Err(keyring_core::Error::NoEntry) => Ok(false),
            Err(error) => Err(error.into()),
        }
    }

    /// The stored sign-in.
    pub fn get(&self) -> Result<Option<SecretString>, Error> {
        self.read(ACCOUNT)
    }

    /// Stores the sign-in, replacing an earlier one.
    pub fn set(&self, secret: &SecretString) -> Result<(), Error> {
        Ok(self.entry(ACCOUNT)?.set_password(secret.expose_secret())?)
    }

    /// Removes the sign-in. `false` if there was none.
    pub fn delete(&self) -> Result<bool, Error> {
        self.remove(ACCOUNT)
    }

    /// The stored email and password. An email has no line break, so the
    /// first one ends it.
    pub fn credentials(&self) -> Result<Option<Credentials>, Error> {
        let stored = self.read(CREDENTIALS)?;
        Ok(stored.and_then(|stored| {
            let (email, password) = stored.expose_secret().split_once('\n')?;
            Some(Credentials::new(email.to_owned(), password.to_owned()))
        }))
    }

    /// Stores the email and the password, replacing earlier ones.
    pub fn set_credentials(&self, credentials: &Credentials) -> Result<(), Error> {
        let text = format!("{}\n{}", credentials.email, credentials.password());
        let text = SecretString::from(text);
        Ok(self
            .entry(CREDENTIALS)?
            .set_password(text.expose_secret())?)
    }

    /// Removes the email and the password. `false` if there were none.
    pub fn delete_credentials(&self) -> Result<bool, Error> {
        self.remove(CREDENTIALS)
    }

    /// The cookies by which Doctolib recognizes the window to sign in.
    pub fn device(&self) -> Result<Option<String>, Error> {
        let stored = self.read(DEVICE)?;
        Ok(stored.map(|stored| stored.expose_secret().to_owned()))
    }

    /// Stores the cookies of the window, replacing earlier ones.
    pub fn set_device(&self, cookies: &str) -> Result<(), Error> {
        Ok(self.entry(DEVICE)?.set_password(cookies)?)
    }

    /// Removes the cookies of the window. `false` if there were none.
    pub fn delete_device(&self) -> Result<bool, Error> {
        self.remove(DEVICE)
    }
}

#[cfg(test)]
mod tests {
    use keyring_core::mock;

    use super::*;

    /// Something to store, with a line break.
    fn made_up() -> String {
        format!("a b\n{}", std::process::id())
    }

    fn fail_next(keychain: &Keychain) {
        let entry = keychain.entry(ACCOUNT).unwrap();
        let cred = entry.as_any().downcast_ref::<mock::Cred>().unwrap();
        cred.set_error(keyring_core::Error::PlatformFailure("broken".into()));
    }

    #[test]
    fn stores_the_credentials_apart() {
        let keychain = Keychain::with_store(mock::Store::new().unwrap());
        assert!(keychain.credentials().unwrap().is_none());
        let credentials = Credentials::new("a@example.org".to_owned(), made_up());
        assert_eq!(format!("{credentials:?}"), "Credentials { .. }");
        keychain.set_credentials(&credentials).unwrap();
        assert!(keychain.get().unwrap().is_none());
        let stored = keychain.credentials().unwrap().unwrap();
        assert_eq!(
            (&*stored.email, stored.password()),
            ("a@example.org", &*made_up())
        );
        assert!(!keychain.delete().unwrap());
        assert!(keychain.delete_credentials().unwrap());
        assert!(!keychain.delete_credentials().unwrap());
    }

    #[test]
    fn stores_the_device_apart() {
        let keychain = Keychain::with_store(mock::Store::new().unwrap());
        assert!(keychain.device().unwrap().is_none());
        keychain.set_device(&made_up()).unwrap();
        assert!(!keychain.delete().unwrap());
        assert_eq!(keychain.device().unwrap().unwrap(), made_up());
        assert!(keychain.delete_device().unwrap());
        assert!(!keychain.delete_device().unwrap());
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
