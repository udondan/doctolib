//! The sign-in of Firefox, from the file with which it restores its windows.
//!
//! Doctolib sets the cookie that keeps a browser signed in only until the
//! browser closes. Firefox keeps such cookies in this file while it runs. The
//! files are only read, and only the cookie of Doctolib is used.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use doctolib_core::Error;
use serde::Deserialize;

/// The cookie that keeps a browser signed in.
const IDENTITY: &str = "KEYCLOAK_IDENTITY";
/// The hosts of Doctolib in Germany.
const HOSTS: [&str; 2] = ["www.doctolib.de", "doctolib.de"];

/// The file while Firefox runs, and the one after it was closed.
const FILES: [&str; 2] = [
    "sessionstore-backups/recovery.jsonlz4",
    "sessionstore.jsonlz4",
];
/// The first bytes of the files. The size of the contents follows.
const MAGIC: &[u8] = b"mozLz40\0";
/// The most a file can hold, against broken ones.
const MAX: usize = 512 * 1024 * 1024;

/// Below the home directory, where Firefox keeps its profiles: on macOS and
/// Linux, also as a Snap or Flatpak.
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

/// The directories with the profiles of Firefox.
fn directories(env: &impl Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let home = env("HOME").map(PathBuf::from).into_iter();
    let home = home.flat_map(|home| PROFILES.map(|path| home.join(path)));
    let windows = env("APPDATA").map(|dir| Path::new(&dir).join("Mozilla/Firefox/Profiles"));
    home.chain(windows).collect()
}

/// The cookie in the contents of a file, if there is one.
fn cookie(data: &[u8]) -> Option<String> {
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
        cookie.name == IDENTITY && HOSTS.contains(&host) && !cookie.value.is_empty()
    });
    found.map(|cookie| cookie.value)
}

/// The sign-in of the profile of Firefox that was used last.
pub(crate) fn sign_in(env: &impl Fn(&str) -> Option<String>) -> Result<String, Error> {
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
    let found = newest.find_map(|(_, file)| cookie(&fs::read(file).ok()?));
    found.ok_or_else(|| {
        let message = "Firefox is not signed in to Doctolib: sign in at https://www.doctolib.de \
                       in Firefox, keep it open, and try again after half a minute";
        Error::InvalidInput(message.to_owned())
    })
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::time::Duration;

    use serde_json::json;

    use super::*;

    fn file(host: &str, name: &str, value: &str) -> Vec<u8> {
        // Firefox has many more fields.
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
    fn reads_only_the_cookie_of_doctolib() {
        let found = |host, name, value| cookie(&file(host, name, value));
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
        assert_eq!(cookie(b""), None);
        assert_eq!(cookie(b"something else"), None);
        assert_eq!(cookie(&whole[..10]), None);
        assert_eq!(cookie(&whole[..whole.len() - 5]), None);
        assert_eq!(cookie(&pack("no JSON")), None);
        assert_eq!(cookie(&pack("{}")), None);
        // A size that would take all memory.
        let huge = [MAGIC, &u32::MAX.to_le_bytes(), &whole[12..]].concat();
        assert_eq!(cookie(&huge), None);
    }

    #[test]
    fn takes_the_profile_that_was_used_last() {
        let home = tempfile::tempdir().unwrap();
        let env = |name: &str| (name == "HOME").then(|| home.path().to_str().unwrap().to_owned());
        assert_eq!(sign_in(&env).unwrap_err().status(), "invalid_input");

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
        assert_eq!(sign_in(&env).unwrap(), "new");
    }

    #[test]
    fn knows_the_place_on_windows() {
        let env = |name: &str| (name == "APPDATA").then(|| "base".to_owned());
        let expected = Path::new("base").join("Mozilla/Firefox/Profiles");
        assert_eq!(directories(&env), [expected]);
    }
}
