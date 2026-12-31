//! The user's blocklist, and the `doctolib block` and `doctolib unblock`
//! commands that edit it.
//!
//! ```toml
//! [[blocked]]
//! url = "https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster"
//! name = "Dr. Erika Muster"
//! note = "private patients only"
//! ```
//!
//! The file sits next to the settings and never leaves the computer.
//! `DOCTOLIB_CONFIG` doesn't affect its location, because that may point to a
//! read-only file, e.g. one mounted into a container.

use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

use anyhow::Context as _;
use doctolib_core::{Client, Country, Error, dirs, profile_slug, tr};
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};

use crate::settings;

/// A blocked profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    /// Doctolib profile page. Applies to all practices of the profile.
    pub(crate) url: String,
    pub(crate) name: String,
    /// Why the user blocked it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) note: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Blocklist {
    #[serde(default)]
    pub(crate) blocked: Vec<Entry>,
}

fn path() -> anyhow::Result<PathBuf> {
    let dir = dirs::config().context(settings::homeless())?;
    Ok(dir.join("blocklist.toml"))
}

impl Blocklist {
    /// Loads the list. Empty if the file doesn't exist.
    pub(crate) fn load() -> anyhow::Result<Self> {
        let path = path()?;
        let text = match fs::read_to_string(&path) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            text => text.with_context(|| settings::unreadable(&path))?,
        };
        toml::from_str(&text).with_context(|| settings::broken(&path))
    }

    fn store(&self) -> anyhow::Result<()> {
        settings::replace(&path()?, &toml::to_string(self)?)
    }

    /// Slugs of the profiles to exclude from searches in `country`.
    pub(crate) fn slugs(&self, country: Country) -> Vec<String> {
        let here = |entry: &&Entry| Country::of_url(&entry.url).is_none_or(|own| own == country);
        let entries = self.blocked.iter().filter(here);
        entries
            .filter_map(|entry| profile_slug(&entry.url))
            .collect()
    }

    /// Finds the entry for a profile URL.
    fn position(&self, url: &str) -> Option<usize> {
        let wanted = (profile_slug(url)?, Country::of_url(url));
        let is = |entry: &Entry| {
            let country = Country::of_url(&entry.url);
            let same = wanted.1.is_none() || country.is_none() || country == wanted.1;
            same && profile_slug(&entry.url).as_ref() == Some(&wanted.0)
        };
        self.blocked.iter().position(is)
    }

    /// A note for users who access a blocked profile directly.
    pub(crate) fn note(&self, url: &str) -> Option<String> {
        let entry = &self.blocked[self.position(url)?];
        let name = &entry.name;
        let text = tr!(
            en: "{name} is on your blocklist",
            de: "{name} steht auf Ihrer Sperrliste",
            fr: "{name} figure dans votre liste de blocage",
            it: "{name} è nella tua lista dei bloccati",
        );
        let note = entry.note.as_ref().map(|note| format!(": {note}"));
        Some(format!("{text}{}", note.unwrap_or_default()))
    }
}

/// [`Blocklist::note`] for the saved list. Ignores an unreadable list, since
/// the command works without it.
pub(crate) fn note(url: &str) -> Option<String> {
    Blocklist::load().ok()?.note(url)
}

/// Blocks a profile or updates its note. Loads the profile first, so that only
/// existing profiles end up on the list.
pub(crate) async fn block(
    client: &Client,
    url: &str,
    note: Option<String>,
) -> anyhow::Result<Entry> {
    let profile = client.profile(url).await?;
    let address = profile.url.split(['?', '#']).next().unwrap_or_default();
    let entry = Entry {
        url: address.to_owned(),
        name: profile.name,
        note: note.filter(|note| !note.trim().is_empty()),
    };
    let mut list = Blocklist::load()?;
    match list.position(&entry.url) {
        Some(at) => list.blocked[at] = entry.clone(),
        None => list.blocked.push(entry.clone()),
    }
    list.store()?;
    Ok(entry)
}

/// Removes a profile from the list.
pub(crate) fn unblock(url: &str) -> anyhow::Result<Entry> {
    let mut list = Blocklist::load()?;
    let missing = || {
        Error::NotFound(tr!(
            en: "{url:?} isn't on your blocklist",
            de: "{url:?} steht nicht auf Ihrer Sperrliste",
            fr: "{url:?} ne figure pas dans votre liste de blocage",
            it: "{url:?} non è nella tua lista dei bloccati",
        ))
    };
    let entry = list.blocked.remove(list.position(url).ok_or_else(missing)?);
    list.store()?;
    Ok(entry)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_a_profile_by_url() {
        let entry = |url: &str, note: Option<&str>| Entry {
            url: url.to_owned(),
            name: "Dr. Erika Muster".to_owned(),
            note: note.map(ToOwned::to_owned),
        };
        let list = Blocklist {
            blocked: vec![
                entry("https://www.doctolib.de/x/y/erika-muster", Some("Botox")),
                entry("https://www.doctolib.fr/x/y/jean-exemple", None),
            ],
        };
        assert_eq!(list.slugs(Country::Germany), ["erika-muster"]);
        assert_eq!(list.slugs(Country::France), ["jean-exemple"]);
        let note = |url| list.note(url);
        let expected = "Dr. Erika Muster is on your blocklist: Botox";
        for url in [
            "https://www.doctolib.de/other/town/erika-muster?pid=practice-3",
            "/x/y/erika-muster/",
            "erika-muster",
        ] {
            assert_eq!(note(url).as_deref(), Some(expected), "{url}");
        }
        assert!(note("https://www.doctolib.fr/x/y/jean-exemple").is_some());
        assert_eq!(note("https://www.doctolib.fr/x/y/erika-muster"), None);
        assert_eq!(note("https://www.doctolib.de/x/y/erika"), None);
        assert_eq!(note(""), None);
    }
}
