//! Files for systems without a keychain, such as servers and containers.
//!
//! [`ENV_SESSION_FILE`] names a file for the session, which only the user can
//! read. [`ENV_EMAIL_FILE`] and [`ENV_PASSWORD_FILE`] name files that the user
//! provides, such as Docker secrets. They are only read, never written.

use std::collections::BTreeMap;
use std::fs::{self, DirBuilder, File, OpenOptions, TryLockError};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use secrecy::{ExposeSecret as _, SecretString};

use super::Credentials;
use crate::{Error, tr};

/// Environment variable with the path of the file to use instead of the
/// keychain. Not supported on Windows, where files have no simple
/// permissions.
pub const ENV_SESSION_FILE: &str = "DOCTOLIB_SESSION_FILE";
/// Environment variables with the paths of files that contain the user's
/// email and password.
pub const ENV_EMAIL_FILE: &str = "DOCTOLIB_EMAIL_FILE";
pub const ENV_PASSWORD_FILE: &str = "DOCTOLIB_PASSWORD_FILE";

/// How long to wait for another process to renew the session.
const PATIENCE: Duration = Duration::from_secs(60);

/// Path from an environment variable.
fn path(env: &impl Fn(&str) -> Option<String>, name: &str) -> Option<PathBuf> {
    let path = env(name).filter(|path| !path.is_empty())?;
    Some(PathBuf::from(path))
}

fn unusable(path: &Path, reason: &impl ToString) -> Error {
    Error::SecretFile {
        path: path.to_owned(),
        reason: reason.to_string(),
    }
}

/// The file that replaces the keychain. JSON with one entry per secret.
#[derive(Debug, Clone)]
pub(super) struct SessionFile {
    path: PathBuf,
}

type Secrets = BTreeMap<String, String>;

impl SessionFile {
    pub(super) fn from_env(env: &impl Fn(&str) -> Option<String>) -> Option<Self> {
        let path = path(env, ENV_SESSION_FILE).filter(|_| cfg!(unix))?;
        Some(Self { path })
    }

    pub(super) fn read(&self, name: &str) -> Result<Option<SecretString>, Error> {
        let mut secrets = self.load()?;
        Ok(secrets.remove(name).map(Into::into))
    }

    /// Saves a secret or, without one, deletes it. Returns whether there was
    /// one before.
    pub(super) fn replace(&self, name: &str, secret: Option<&str>) -> Result<bool, Error> {
        let failed = |error| unusable(&self.path, &error);
        let directory = self.path.parent().unwrap_or(Path::new(""));
        create_private(directory).map_err(failed)?;
        let lock = self.lock_file("lock").map_err(failed)?;
        lock.lock().map_err(failed)?;
        let mut secrets = self.load()?;
        let before = match secret {
            Some(secret) => secrets.insert(name.to_owned(), secret.to_owned()),
            None => secrets.remove(name),
        };
        if secret.is_some() || before.is_some() {
            self.save(&secrets).map_err(failed)?;
        }
        Ok(before.is_some())
    }

    /// Waits until no other process is renewing the session and keeps others
    /// from doing so until the result is dropped. Doctolib replaces the cookie
    /// with every renewal, so two at once could save an outdated one.
    pub(super) async fn exclusive(&self) -> Result<File, Error> {
        let failed = |error| unusable(&self.path, &error);
        create_private(self.path.parent().unwrap_or(Path::new(""))).map_err(failed)?;
        let lock = self.lock_file("renew").map_err(failed)?;
        let start = Instant::now();
        while let Err(error) = lock.try_lock() {
            let wait = matches!(error, TryLockError::WouldBlock) && start.elapsed() < PATIENCE;
            wait.then_some(()).ok_or(failed(io::Error::from(error)))?;
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Ok(lock)
    }

    fn lock_file(&self, extension: &str) -> io::Result<File> {
        let path = self.path.with_added_extension(extension);
        private(OpenOptions::new().write(true).create(true).truncate(false)).open(path)
    }

    fn load(&self) -> Result<Secrets, Error> {
        let found = match fs::metadata(&self.path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Secrets::new()),
            found => found.map_err(|error| unusable(&self.path, &error))?,
        };
        if !is_private(&found) {
            let reason = tr!(
                en: "other users can access it, run `chmod 600` on it",
                de: "Andere Benutzer haben Zugriff darauf. Führen Sie `chmod 600` dafür aus",
                fr: "d'autres utilisateurs y ont accès, appliquez-lui `chmod 600`",
                it: "altri utenti possono accedervi, esegui `chmod 600` sul file",
            );
            return Err(unusable(&self.path, &reason));
        }
        let text = fs::read(&self.path).map_err(|error| unusable(&self.path, &error))?;
        // The parser's message could quote a secret.
        serde_json::from_slice(&text).map_err(|_| {
            let reason = tr!(
                en: "it wasn't written by doctolib",
                de: "Sie stammt nicht von doctolib",
                fr: "il n'a pas été écrit par doctolib",
                it: "non è stato scritto da doctolib",
            );
            unusable(&self.path, &reason)
        })
    }

    /// Replaces the file at once, so that it's never incomplete.
    fn save(&self, secrets: &Secrets) -> io::Result<()> {
        let temporary = self.path.with_added_extension("tmp");
        // Left over if a process was killed. It may have other permissions.
        let _ = fs::remove_file(&temporary);
        let mut file = private(OpenOptions::new().write(true).create_new(true)).open(&temporary)?;
        file.write_all(&serde_json::to_vec(secrets)?)?;
        file.sync_all()?;
        fs::rename(&temporary, &self.path)
    }
}

/// Lets only the user access the file that is about to be created.
fn private(options: &mut OpenOptions) -> &mut OpenOptions {
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(options, 0o600);
    options
}

/// Creates a directory that only the user can access, if it doesn't exist.
fn create_private(directory: &Path) -> io::Result<()> {
    let mut builder = DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.recursive(true).create(directory)
}

/// Whether neither the group nor others have any permissions.
#[cfg(unix)]
fn is_private(found: &fs::Metadata) -> bool {
    std::os::unix::fs::PermissionsExt::mode(&found.permissions()).trailing_zeros() >= 6
}

#[cfg(not(unix))]
fn is_private(_: &fs::Metadata) -> bool {
    false
}

/// Files with the user's email and password.
#[derive(Debug, Clone)]
pub(super) struct CredentialFiles {
    email: PathBuf,
    password: PathBuf,
}

impl CredentialFiles {
    /// `None` unless both files are set.
    pub(super) fn from_env(env: &impl Fn(&str) -> Option<String>) -> Option<Self> {
        Some(Self {
            email: path(env, ENV_EMAIL_FILE)?,
            password: path(env, ENV_PASSWORD_FILE)?,
        })
    }

    pub(super) fn read(&self) -> Result<Credentials, Error> {
        let read = |path: &Path| {
            let text = fs::read_to_string(path).map_err(|error| unusable(path, &error))?;
            let text = SecretString::from(text);
            // Editors add a line break at the end.
            let line = text.expose_secret().trim_end_matches(['\r', '\n']);
            if line.is_empty() {
                let reason = tr!(
                    en: "it is empty",
                    de: "Sie ist leer",
                    fr: "il est vide",
                    it: "è vuoto",
                );
                return Err(unusable(path, &reason));
            }
            Ok(line.to_owned())
        };
        let email = read(&self.email)?.trim().to_owned();
        Ok(Credentials::new(email, read(&self.password)?))
    }

    /// Changes whenever one of the files does.
    pub(super) fn version(&self) -> String {
        let changed = |path: &PathBuf| {
            let time = fs::metadata(path).and_then(|found| found.modified()).ok()?;
            time.duration_since(SystemTime::UNIX_EPOCH).ok()
        };
        let times = [&self.email, &self.password].map(changed);
        let times = times.map(|time| time.unwrap_or_default().as_nanos().to_string());
        times.join("-")
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;
    use crate::{Keychain, Lang};

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    /// Environment with these variables.
    fn env(variables: Vec<(&'static str, PathBuf)>) -> impl Fn(&str) -> Option<String> {
        move |name| {
            let found = variables.iter().find(|(variable, _)| *variable == name)?;
            Some(found.1.to_str()?.to_owned())
        }
    }

    #[test]
    fn stores_secrets_in_a_private_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new/session.json");
        // Without the variable, this would open the real keychain.
        let keychain = Keychain::open(&env(vec![(ENV_SESSION_FILE, path.clone())])).unwrap();
        assert!(keychain.is_file());
        assert!(!format!("{keychain:?}").contains("made up"));
        assert!(keychain.get().unwrap().is_none());
        assert!(!keychain.delete().unwrap());
        assert!(!path.exists());

        keychain.set(&"made up".into()).unwrap();
        // Another process may have been killed while saving.
        fs::write(path.with_added_extension("tmp"), "").unwrap();
        keychain.set_device("a=b").unwrap();
        for (path, expected) in [
            (&*path, 0o600),
            (&path.with_added_extension("lock"), 0o600),
            (path.parent().unwrap(), 0o700),
        ] {
            assert_eq!(mode(path), expected, "{}", path.display());
        }
        assert!(!path.with_added_extension("tmp").exists());
        assert_eq!(keychain.get().unwrap().unwrap().expose_secret(), "made up");
        assert!(keychain.delete().unwrap());
        assert!(keychain.get().unwrap().is_none());
        assert_eq!(keychain.device().unwrap().unwrap(), "a=b");

        // The name doesn't matter, not even if it looks like that of a lock.
        let path = dir.path().join("session.lock");
        let keychain = Keychain::open(&env(vec![(ENV_SESSION_FILE, path)])).unwrap();
        keychain.set(&"made up".into()).unwrap();
        assert!(keychain.get().unwrap().is_some());
    }

    #[test]
    fn refuses_unsuitable_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.json");
        let file = SessionFile { path: path.clone() };
        let problem = || {
            let error = file.read("x").unwrap_err();
            assert_eq!(error.status(), "keychain_error");
            error.to_string()
        };
        fs::write(&path, "{\"x\": 1234}").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        assert!(problem().contains("chmod 600"));
        assert!(file.replace("x", Some("y")).is_err());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let text = problem();
        assert!(text.contains("wasn't written by doctolib"), "{text}");
        assert!(!text.contains("1234"));
        for lang in Lang::ALL {
            assert_ne!(lang.within(problem), "");
        }

        // The parent isn't a directory.
        let below = SessionFile {
            path: path.join("session.json"),
        };
        assert!(below.read("x").is_err() && below.replace("x", None).is_err());
    }

    #[tokio::test]
    async fn renews_only_once_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let file = SessionFile {
            path: dir.path().join("session.json"),
        };
        let first = file.exclusive().await.unwrap();
        let other = file.exclusive();
        tokio::pin!(other);
        let early = tokio::time::timeout(Duration::from_millis(200), &mut other).await;
        assert!(early.is_err());
        drop(first);
        other.await.unwrap();

        // The parent isn't a directory.
        let below = SessionFile {
            path: dir.path().join("session.json.renew/session.json"),
        };
        assert!(below.exclusive().await.is_err());
    }

    #[test]
    fn reads_the_credentials() {
        let dir = tempfile::tempdir().unwrap();
        let (email, password) = (dir.path().join("email"), dir.path().join("password"));
        let made_up = format!(" a b{} ", std::process::id());
        fs::write(&email, "a@example.org \n").unwrap();
        fs::write(&password, format!("{made_up}\r\n")).unwrap();
        let variables = vec![
            (ENV_SESSION_FILE, dir.path().join("session.json")),
            (ENV_EMAIL_FILE, email.clone()),
            (ENV_PASSWORD_FILE, password.clone()),
        ];
        let one = CredentialFiles::from_env(&env(variables[..2].to_vec()));
        assert!(one.is_none());
        let keychain = Keychain::open(&env(variables)).unwrap();
        let found = keychain.credentials().unwrap().unwrap();
        assert_eq!(
            (&*found.email, found.password()),
            ("a@example.org", &*made_up)
        );
        // They belong to the user.
        assert!(!keychain.delete_credentials().unwrap());
        assert!(keychain.credentials().unwrap().is_some());

        let version = keychain.credentials_version().unwrap();
        assert_eq!(keychain.credentials_version().unwrap(), version);
        let later = SystemTime::now() + Duration::from_secs(5);
        let file = File::options().write(true).open(&password).unwrap();
        file.set_modified(later).unwrap();
        assert_ne!(keychain.credentials_version().unwrap(), version);

        fs::write(&password, "\n").unwrap();
        let empty = keychain.credentials().unwrap_err().to_string();
        assert!(empty.contains("it is empty"), "{empty}");
        fs::remove_file(&email).unwrap();
        assert!(keychain.credentials().is_err());
        assert_ne!(keychain.credentials_version().unwrap(), "");
    }
}
