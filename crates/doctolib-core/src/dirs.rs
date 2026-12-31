//! Where `doctolib` keeps its files.
//!
//! On Linux and macOS, configuration lives in `~/.config/doctolib` and state,
//! such as request timestamps, in `~/.local/state/doctolib`.
//! `$XDG_CONFIG_HOME` and `$XDG_STATE_HOME` override this. On Windows, the
//! files are in `%APPDATA%` and `%LOCALAPPDATA%`.

#[cfg(not(windows))]
use std::ffi::OsString;
#[cfg(not(windows))]
use std::path::Path;
use std::path::PathBuf;

const NAME: &str = "doctolib";

/// Configuration directory, or `None` if the home directory is unknown.
#[cfg(not(windows))]
pub fn config() -> Option<PathBuf> {
    xdg(
        std::env::var_os("XDG_CONFIG_HOME"),
        directories::BaseDirs::new()
            .map(|dirs| dirs.home_dir().to_owned())
            .as_deref(),
        ".config",
    )
}

/// Configuration directory, or `None` if the home directory is unknown.
#[cfg(windows)]
pub fn config() -> Option<PathBuf> {
    directories::ProjectDirs::from("", "", NAME).map(|dirs| dirs.config_dir().to_owned())
}

/// State directory, or `None` if the home directory is unknown.
#[cfg(not(windows))]
pub fn state() -> Option<PathBuf> {
    xdg(
        std::env::var_os("XDG_STATE_HOME"),
        directories::BaseDirs::new()
            .map(|dirs| dirs.home_dir().to_owned())
            .as_deref(),
        ".local/state",
    )
}

/// State directory, or `None` if the home directory is unknown.
#[cfg(windows)]
pub fn state() -> Option<PathBuf> {
    directories::ProjectDirs::from("", "", NAME).map(|dirs| dirs.data_local_dir().to_owned())
}

/// Resolves an XDG directory, falling back to its default in the home
/// directory. Relative paths are ignored, as the specification requires.
#[cfg(not(windows))]
fn xdg(variable: Option<OsString>, home: Option<&Path>, default: &str) -> Option<PathBuf> {
    let base = variable
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| home.map(|home| home.join(default)))?;
    Some(base.join(NAME))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(not(windows))]
    fn respects_the_environment_variable() {
        assert_eq!(
            xdg(
                Some("/xdg".into()),
                Some(Path::new("/home/me")),
                ".local/state"
            ),
            Some(PathBuf::from("/xdg/doctolib"))
        );
    }

    #[test]
    #[cfg(not(windows))]
    fn falls_back_to_the_home_directory() {
        let home = Some(Path::new("/home/me"));
        let expected = Some(PathBuf::from("/home/me/.local/state/doctolib"));
        assert_eq!(xdg(None, home, ".local/state"), expected);
        assert_eq!(xdg(Some("".into()), home, ".local/state"), expected);
        assert_eq!(xdg(Some("relative".into()), home, ".local/state"), expected);
    }

    #[test]
    #[cfg(not(windows))]
    fn requires_a_home_directory() {
        assert_eq!(xdg(None, None, ".local/state"), None);
    }

    #[test]
    fn uses_its_own_directory() {
        for dir in [config().unwrap(), state().unwrap()] {
            assert!(dir.components().any(|part| part.as_os_str() == NAME));
        }
    }
}
