//! Caches profiles on disk, because searches keep loading the same ones and
//! they rarely change. Available slots are never cached.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::{Client, Error};

/// How long a cached profile is used.
const MAX_AGE: Duration = Duration::from_hours(24);

/// Marks profiles that were loaded with the user's session.
const ACCOUNT: &str = ".account";

/// Whether a file was saved recently enough. Files from the future don't
/// count.
fn is_fresh(path: &Path) -> io::Result<bool> {
    let saved = fs::metadata(path)?.modified()?;
    let age = SystemTime::now().duration_since(saved);
    Ok(age.is_ok_and(|age| age < MAX_AGE))
}

fn read(path: &Path) -> Option<Value> {
    is_fresh(path).ok().filter(|fresh| *fresh)?;
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

/// Saves a response and deletes outdated ones.
fn write(path: &Path, response: &Value) -> io::Result<()> {
    let directory = path.parent().unwrap_or(Path::new(""));
    fs::create_dir_all(directory)?;
    for file in fs::read_dir(directory)? {
        let file = file?.path();
        if !is_fresh(&file).unwrap_or(true) {
            // Another process may have deleted it already.
            let _ = fs::remove_file(file);
        }
    }
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&temporary, serde_json::to_vec(response)?)?;
    fs::rename(&temporary, path)
}

impl Client {
    /// Makes this client load profiles again even if they are cached. The new
    /// ones replace those in the cache.
    #[must_use]
    pub fn refresh(mut self, refresh: bool) -> Self {
        self.refresh = refresh;
        self
    }

    /// Deletes cached profiles that were loaded with the user's session.
    pub fn forget_account(&self) -> io::Result<()> {
        let Some(directory) = self.profiles.as_ref().filter(|path| path.is_dir()) else {
            return Ok(());
        };
        let ending = format!("{ACCOUNT}.json");
        for file in fs::read_dir(directory)? {
            let file = file?;
            if file.file_name().to_string_lossy().ends_with(&ending) {
                fs::remove_file(file.path())?;
            }
        }
        Ok(())
    }

    /// File for a part of a profile. `None` without a cache, or if the slug
    /// can't be a file name.
    fn cache_file(&self, slug: &str, part: &str) -> Option<PathBuf> {
        let safe = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
        let directory = self.profiles.as_ref()?;
        // Signed-in users may see more.
        let who = if self.is_signed_in() { ACCOUNT } else { "" };
        let name = format!("{}-{slug}.{part}{who}.json", self.country.code());
        (!slug.is_empty() && slug.chars().all(safe)).then(|| directory.join(name))
    }

    /// Loads a part of a profile from the cache or from Doctolib.
    pub(crate) async fn cached<T: DeserializeOwned>(
        &self,
        (slug, part): (&str, &str),
        (path, query): (&str, &[(&str, String)]),
        refresh: bool,
    ) -> Result<T, Error> {
        let file = self.cache_file(slug, part);
        let known = file.as_deref().filter(|_| !refresh).and_then(read);
        if let Some(found) = known.and_then(|response| T::deserialize(response).ok()) {
            return Ok(found);
        }
        let response: Value = self.doctolib.get(path, query).await?;
        let found = T::deserialize(&response).map_err(|error| Error::UnexpectedAnswer {
            path: path.to_owned(),
            reason: error.to_string(),
        })?;
        // If saving fails, we just send another request next time.
        if let Some(Err(error)) = file.map(|file| write(&file, &response)) {
            tracing::warn!(kind = %error.kind(), "can't use the profile cache");
        }
        Ok(found)
    }
}
