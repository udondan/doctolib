//! Directory for the files that `WebView2` needs while the window is open.
//!
//! Even a private window needs one. By default, it would be next to the
//! program, which may not be writable.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, SystemTime};

/// A new directory below the user's temporary directory. Deleted when dropped.
pub(super) struct Data(PathBuf);

impl Data {
    pub(super) fn new() -> io::Result<Self> {
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        let name = (std::process::id(), now.unwrap_or_default().as_nanos());
        let path = std::env::temp_dir().join(format!("doctolib-{}-{}", name.0, name.1));
        fs::create_dir(&path)?;
        Ok(Self(path))
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Data {
    fn drop(&mut self) {
        // The browser's processes keep files open for a moment.
        for _ in 0..50 {
            if fs::remove_dir_all(&self.0).is_ok() {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}
