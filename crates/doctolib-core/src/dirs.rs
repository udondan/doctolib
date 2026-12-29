//! Where `doctolib` keeps its state, like the times of its requests: on Linux
//! and macOS in `~/.local/state/doctolib` or below `$XDG_STATE_HOME`, on
//! Windows below `%LOCALAPPDATA%`.

#[cfg(not(windows))]
use std::ffi::OsString;
#[cfg(not(windows))]
use std::path::Path;
use std::path::PathBuf;

const NAME: &str = "doctolib";

/// The directory of the state, like the times of the requests. `None` if the home
/// directory is unknown.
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

/// The directory of the state, like the times of the requests. `None` if the home
/// directory is unknown.
#[cfg(windows)]
pub fn state() -> Option<PathBuf> {
    directories::ProjectDirs::from("", "", NAME).map(|dirs| dirs.data_local_dir().to_owned())
}

/// The directory of `doctolib` below the XDG variable, or below its default
/// in the home directory. The specification ignores relative paths.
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
    fn follows_the_variable() {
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
    fn needs_a_home_directory() {
        assert_eq!(xdg(None, None, ".local/state"), None);
    }

    #[test]
    fn lies_in_its_own_directory() {
        let dir = state().unwrap();
        assert!(dir.components().any(|part| part.as_os_str() == NAME));
    }
}
