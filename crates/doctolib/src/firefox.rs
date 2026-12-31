//! Reads the sign-in from Firefox's session restore file.
//!
//! Doctolib's sign-in cookie only lasts until the browser is closed, and
//! Firefox keeps such cookies in this file while it's running. The file is
//! only read, and nothing but the Doctolib cookie is used.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use doctolib_core::{Country, Error, tr};
use serde::Deserialize;

/// The cookie that keeps a browser signed in.
const IDENTITY: &str = "KEYCLOAK_IDENTITY";

/// Session files while Firefox is running and after it was closed.
const FILES: [&str; 2] = [
    "sessionstore-backups/recovery.jsonlz4",
    "sessionstore.jsonlz4",
];
/// Magic bytes at the start of the file, followed by the uncompressed size.
const MAGIC: &[u8] = b"mozLz40\0";
/// Maximum size to accept, as protection against corrupt files.
const MAX: usize = 512 * 1024 * 1024;

/// Where Firefox keeps its profiles, relative to the home directory. Covers
/// macOS and Linux, including Snap and Flatpak.
const PROFILES: [&str; 5] = [
    "Library/Application Support/Firefox/Profiles",
    ".mozilla/firefox",
    ".config/mozilla/firefox",
    "snap/firefox/common/.mozilla/firefox",
    ".var/app/org.mozilla.firefox/.mozilla/firefox",
];

#[derive(Deserialize)]
struct Session {
    #[serde(default)]
    cookies: Vec<Cookie>,
}

#[derive(Deserialize)]
struct Cookie {
    #[serde(default)]
    host: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    value: String,
}

/// Directories that contain Firefox profiles.
fn directories(env: &impl Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let home = env("HOME").map(PathBuf::from).into_iter();
    let home = home.flat_map(|home| PROFILES.map(|path| home.join(path)));
    let windows = env("APPDATA").map(|dir| Path::new(&dir).join("Mozilla/Firefox/Profiles"));
    home.chain(windows).collect()
}

/// Extracts the cookie for a country's site from a session file, if present.
fn cookie(data: &[u8], country: Country) -> Option<String> {
    let data = data.strip_prefix(MAGIC)?;
    let (size, data) = data.split_first_chunk::<4>()?;
    let size = usize::try_from(u32::from_le_bytes(*size)).ok()?;
    if size > MAX {
        return None;
    }
    let text = lz4_flex::block::decompress(data, size).ok()?;
    let session: Session = serde_json::from_slice(&text).ok()?;
    let mut cookies = session.cookies.into_iter();
    let found = cookies.find(|cookie| {
        let host = cookie.host.trim_start_matches('.');
        let ours = Country::of_url(&format!("https://{host}")) == Some(country);
        cookie.name == IDENTITY && ours && !cookie.value.is_empty()
    });
    found.map(|cookie| cookie.value)
}

/// Returns the sign-in from the most recently used Firefox profile.
pub(crate) fn sign_in(
    env: &impl Fn(&str) -> Option<String>,
    country: Country,
) -> Result<String, Error> {
    let site = country.base_url();
    let profiles = directories(env)
        .into_iter()
        .filter_map(|dir| fs::read_dir(dir).ok());
    let profiles = profiles.flatten().flatten().map(|entry| entry.path());
    let files = profiles.flat_map(|profile| FILES.map(|file| profile.join(file)));
    let mut files: Vec<(SystemTime, PathBuf)> = files
        .filter_map(|file| Some((fs::metadata(&file).ok()?.modified().ok()?, file)))
        .collect();
    files.sort();
    let mut newest = files.into_iter().rev();
    let found = newest.find_map(|(_, file)| cookie(&fs::read(file).ok()?, country));
    found.ok_or_else(|| {
        Error::InvalidInput(tr!(
            en: "Firefox isn't signed in to Doctolib: sign in at {site} in Firefox, keep it open, and try again after 30 seconds",
            de: "Firefox ist nicht bei Doctolib angemeldet. Melden Sie sich in Firefox auf {site} an, lassen Sie es geöffnet und versuchen Sie es nach 30 Sekunden erneut",
            fr: "Firefox n'est pas connecté à Doctolib : connectez-vous sur {site} dans Firefox, laissez-le ouvert et réessayez après 30 secondes",
            it: "Firefox non ha effettuato l'accesso a Doctolib: accedi su {site} con Firefox, lascialo aperto e riprova dopo 30 secondi",
        ))
    })
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::time::Duration;

    use serde_json::json;

    use super::*;

    fn file(host: &str, name: &str, value: &str) -> Vec<u8> {
        // Real files have many more fields.
        let session = json!({
            "version": ["sessionrestore", 1], "windows": [{ "tabs": [] }],
            "cookies": [{}, { "host": host, "name": name, "value": value, "path": "/" }],
        });
        pack(&session.to_string())
    }

    fn pack(text: &str) -> Vec<u8> {
        let size = u32::try_from(text.len()).unwrap().to_le_bytes();
        [MAGIC, &size, &lz4_flex::block::compress(text.as_bytes())].concat()
    }

    #[test]
    fn reads_only_the_doctolib_cookie() {
        let found = |host, name, value| cookie(&file(host, name, value), Country::Germany);
        for host in ["www.doctolib.de", ".doctolib.de"] {
            assert_eq!(found(host, IDENTITY, "x").as_deref(), Some("x"));
        }
        assert_eq!(found("doctolib.de.example.org", IDENTITY, "x"), None);
        assert_eq!(found("www.doctolib.de", "other", "x"), None);
        assert_eq!(found("www.doctolib.de", IDENTITY, ""), None);
    }

    #[test]
    fn skips_broken_files() {
        let whole = file("www.doctolib.de", IDENTITY, "x");
        assert_eq!(cookie(b"", Country::Germany), None);
        assert_eq!(cookie(b"something else", Country::Germany), None);
        assert_eq!(cookie(&whole[..10], Country::Germany), None);
        assert_eq!(cookie(&whole[..whole.len() - 5], Country::Germany), None);
        assert_eq!(cookie(&pack("no JSON"), Country::Germany), None);
        assert_eq!(cookie(&pack("{}"), Country::Germany), None);
        // A size that would use up all memory.
        let huge = [MAGIC, &u32::MAX.to_le_bytes(), &whole[12..]].concat();
        assert_eq!(cookie(&huge, Country::Germany), None);
    }

    #[test]
    fn uses_the_most_recent_profile() {
        let home = tempfile::tempdir().unwrap();
        let env = |name: &str| (name == "HOME").then(|| home.path().to_str().unwrap().to_owned());
        assert_eq!(
            sign_in(&env, Country::Germany).unwrap_err().status(),
            "invalid_input"
        );

        let now = SystemTime::now();
        for (path, value, age) in [
            (".mozilla/firefox/a/sessionstore.jsonlz4", "old", 60),
            (
                ".mozilla/firefox/b/sessionstore-backups/recovery.jsonlz4",
                "new",
                10,
            ),
            (".config/mozilla/firefox/c/sessionstore.jsonlz4", "", 0),
        ] {
            let path = home.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, file("www.doctolib.de", IDENTITY, value)).unwrap();
            let file = File::options().write(true).open(&path).unwrap();
            file.set_modified(now - Duration::from_secs(age)).unwrap();
        }
        assert_eq!(sign_in(&env, Country::Germany).unwrap(), "new");
    }

    #[test]
    fn uses_the_windows_directories() {
        let env = |name: &str| (name == "APPDATA").then(|| "base".to_owned());
        let expected = Path::new("base").join("Mozilla/Firefox/Profiles");
        assert_eq!(directories(&env), [expected]);
    }
}
