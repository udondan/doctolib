//! Small JSON files shared by all of the user's processes.

use std::fs::{self, File};
use std::io;
use std::path::Path;

use serde::Serialize;
use serde::de::DeserializeOwned;

/// Updates the contents of `path`, starting from the default if the file
/// doesn't exist. The lock is a separate file, because the data file is
/// replaced atomically and never left half-written.
pub(crate) fn update<S, T>(path: &Path, change: impl FnOnce(&mut S) -> T) -> io::Result<T>
where
    S: Default + Serialize + DeserializeOwned,
{
    fs::create_dir_all(path.parent().unwrap_or(Path::new("")))?;
    let lock = File::create(path.with_extension("lock"))?;
    lock.lock()?;
    let mut contents = match fs::read(path) {
        Ok(text) => serde_json::from_slice(&text)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => S::default(),
        Err(error) => return Err(error),
    };
    let result = change(&mut contents);
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, serde_json::to_vec(&contents)?)?;
    fs::rename(&temporary, path)?;
    Ok(result)
}
