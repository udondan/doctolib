//! Stores the sign-in in the system keychain (macOS Keychain, Windows
//! Credential Manager, or Secret Service on Linux). It is only kept in a file
//! if the user sets [`ENV_SESSION_FILE`].

mod file;
mod platform;

use std::fmt;
use std::fs::File;
use std::sync::Arc;

use keyring_core::{CredentialStore, Entry};
use secrecy::{ExposeSecret as _, SecretString};

use crate::Error;
use file::{CredentialFiles, SessionFile};

pub use file::{ENV_EMAIL_FILE, ENV_PASSWORD_FILE, ENV_SESSION_FILE};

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
    store: Store,
    /// Files with the email and password. They take precedence.
    given: Option<CredentialFiles>,
}

#[derive(Clone)]
enum Store {
    System(Arc<CredentialStore>),
    File(SessionFile),
}

impl fmt::Debug for Keychain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let store = match &self.store {
            Store::System(store) => store.vendor(),
            Store::File(file) => format!("{file:?}"),
        };
        f.debug_struct("Keychain")
            .field("store", &store)
            .finish_non_exhaustive()
    }
}

fn entry(store: &Arc<CredentialStore>, account: &str) -> Result<Entry, Error> {
    Ok(store.build(SERVICE, account, None)?)
}

impl Keychain {
    /// Uses the given store, e.g. a mock in tests.
    pub fn with_store(store: Arc<CredentialStore>) -> Self {
        Self {
            store: Store::System(store),
            given: None,
        }
    }

    /// Opens the file from [`ENV_SESSION_FILE`] or, if that isn't set, the
    /// system keychain.
    pub fn open(env: &impl Fn(&str) -> Option<String>) -> Result<Self, Error> {
        let store = match SessionFile::from_env(env) {
            Some(file) => Store::File(file),
            None => Store::System(platform::open(env)?),
        };
        let given = CredentialFiles::from_env(env);
        Ok(Self { store, given })
    }

    /// Whether this is a file, not the system keychain.
    pub fn is_file(&self) -> bool {
        matches!(self.store, Store::File(_))
    }

    /// Identifies the current contents of the files with the email and
    /// password. `None` if there are no such files.
    pub fn credentials_version(&self) -> Option<String> {
        self.given.as_ref().map(CredentialFiles::version)
    }

    /// Keeps other processes from renewing the session until the result is
    /// dropped. Keychains don't support that.
    pub(crate) async fn exclusive(&self) -> Result<Option<File>, Error> {
        match &self.store {
            Store::System(_) => Ok(None),
            Store::File(file) => file.exclusive().await.map(Some),
        }
    }

    fn read(&self, account: &str) -> Result<Option<SecretString>, Error> {
        let store = match &self.store {
            Store::System(store) => store,
            Store::File(file) => return file.read(account),
        };
        let entry = entry(store, account)?;
        let found = if account == DEVICE {
            let text = |bytes| {
                let text = String::from_utf8(bytes);
                text.map_err(|error| keyring_core::Error::BadEncoding(error.into_bytes()))
            };
            entry.get_secret().and_then(text)
        } else {
            entry.get_password()
        };
        match found {
            Ok(secret) => Ok(Some(secret.into())),
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    fn write(&self, account: &str, secret: &str) -> Result<(), Error> {
        match &self.store {
            // Windows stores passwords as UTF-16 and limits entries to 2560
            // bytes, which the many cookies would exceed.
            Store::System(store) if account == DEVICE => {
                Ok(entry(store, account)?.set_secret(secret.as_bytes())?)
            }
            Store::System(store) => Ok(entry(store, account)?.set_password(secret)?),
            Store::File(file) => file.replace(account, Some(secret)).map(drop),
        }
    }

    fn remove(&self, account: &str) -> Result<bool, Error> {
        let store = match &self.store {
            Store::System(store) => store,
            Store::File(file) => return file.replace(account, None),
        };
        match entry(store, account)?.delete_credential() {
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
        self.write(ACCOUNT, secret.expose_secret())
    }

    /// Deletes the sign-in cookie. Returns `false` if there was none.
    pub fn delete(&self) -> Result<bool, Error> {
        self.remove(ACCOUNT)
    }

    /// Returns the saved email and password. They're separated by the first
    /// line break, which an email can't contain.
    pub fn credentials(&self) -> Result<Option<Credentials>, Error> {
        if let Some(files) = &self.given {
            return files.read().map(Some);
        }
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
        self.write(CREDENTIALS, text.expose_secret())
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
        self.write(DEVICE, cookies)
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

    fn fail_next(store: &Arc<CredentialStore>) {
        let entry = entry(store, ACCOUNT).unwrap();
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
        let store: Arc<CredentialStore> = mock::Store::new().unwrap();
        let keychain = Keychain::with_store(Arc::clone(&store));
        fail_next(&store);
        assert_eq!(keychain.get().unwrap_err().status(), "keychain_error");
        fail_next(&store);
        assert!(keychain.set(&"secret".into()).is_err());
        fail_next(&store);
        assert!(keychain.delete().is_err());
    }
}
