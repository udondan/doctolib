//! Stores the sign-in in the system keychain (macOS Keychain, Windows
//! Credential Manager, or Secret Service on Linux), never in a file.

mod platform;

use std::fmt;
use std::sync::Arc;

use keyring_core::{CredentialStore, Entry};
use secrecy::{ExposeSecret as _, SecretString};

use crate::Error;

/// Environment variable that disables the keychain.
pub const ENV_NO_KEYCHAIN: &str = "DOCTOLIB_NO_KEYCHAIN";

const SERVICE: &str = "doctolib";
const ACCOUNT: &str = "session";
const CREDENTIALS: &str = "credentials";
const DEVICE: &str = "device";

/// Email and password for filling in Doctolib's sign-in page.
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

    /// The password. Only used to fill in the sign-in page.
    pub fn password(&self) -> &str {
        self.password.expose_secret()
    }
}

/// Storage for the sign-in.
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
    /// Uses the given store, e.g. a mock in tests.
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

    /// Returns the saved sign-in cookie.
    pub fn get(&self) -> Result<Option<SecretString>, Error> {
        self.read(ACCOUNT)
    }

    /// Saves the sign-in cookie, replacing any previous one.
    pub fn set(&self, secret: &SecretString) -> Result<(), Error> {
        Ok(self.entry(ACCOUNT)?.set_password(secret.expose_secret())?)
    }

    /// Deletes the sign-in cookie. Returns `false` if there was none.
    pub fn delete(&self) -> Result<bool, Error> {
        self.remove(ACCOUNT)
    }

    /// Returns the saved email and password. They're separated by the first
    /// line break, which an email can't contain.
    pub fn credentials(&self) -> Result<Option<Credentials>, Error> {
        let stored = self.read(CREDENTIALS)?;
        Ok(stored.and_then(|stored| {
            let (email, password) = stored.expose_secret().split_once('\n')?;
            Some(Credentials::new(email.to_owned(), password.to_owned()))
        }))
    }

    /// Saves the email and password, replacing any previous ones.
    pub fn set_credentials(&self, credentials: &Credentials) -> Result<(), Error> {
        let text = format!("{}\n{}", credentials.email, credentials.password());
        let text = SecretString::from(text);
        Ok(self
            .entry(CREDENTIALS)?
            .set_password(text.expose_secret())?)
    }

    /// Deletes the email and password. Returns `false` if there were none.
    pub fn delete_credentials(&self) -> Result<bool, Error> {
        self.remove(CREDENTIALS)
    }

    /// Returns the cookies that let Doctolib recognize the sign-in window.
    pub fn device(&self) -> Result<Option<String>, Error> {
        let stored = self.read(DEVICE)?;
        Ok(stored.map(|stored| stored.expose_secret().to_owned()))
    }

    /// Saves the window's cookies, replacing any previous ones.
    pub fn set_device(&self, cookies: &str) -> Result<(), Error> {
        Ok(self.entry(DEVICE)?.set_password(cookies)?)
    }

    /// Deletes the window's cookies. Returns `false` if there were none.
    pub fn delete_device(&self) -> Result<bool, Error> {
        self.remove(DEVICE)
    }
}

#[cfg(test)]
mod tests {
    use keyring_core::mock;

    use super::*;

    /// A value that contains a line break.
    fn made_up() -> String {
        format!("a b\n{}", std::process::id())
    }

    fn fail_next(keychain: &Keychain) {
        let entry = keychain.entry(ACCOUNT).unwrap();
        let cred = entry.as_any().downcast_ref::<mock::Cred>().unwrap();
        cred.set_error(keyring_core::Error::PlatformFailure("broken".into()));
    }

    #[test]
    fn stores_credentials_separately() {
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
    fn stores_device_cookies_separately() {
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
