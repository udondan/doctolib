//! Small JSON files that all processes of the user share.

use std::fs::{self, File};
use std::io;
use std::path::Path;

use serde::Serialize;
use serde::de::DeserializeOwned;

/// Changes the contents of `path`, or its default if there is no file. The
/// lock is a file of its own, because the file itself is replaced at once and
/// never half written.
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
