//! The practitioners and practices that the user does not want to see, and
//! `doctolib block` and `doctolib unblock`, which change the list.
//!
//! ```toml
//! [[blocked]]
//! url = "https://www.doctolib.de/zahnmedizin/musterstadt/erika-muster"
//! name = "Dr. Erika Muster"
//! note = "only for self-payers"
//! ```
//!
//! The file is next to the settings and never leaves the computer.

use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

use anyhow::Context as _;
use doctolib_core::{Client, Country, Error, profile_slug};
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};

use crate::settings::{self, Settings};

/// A blocked profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    /// The page on Doctolib. It counts for all practices of the profile.
    pub(crate) url: String,
    pub(crate) name: String,
    /// Why it is blocked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) note: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Blocklist {
    #[serde(default)]
    pub(crate) blocked: Vec<Entry>,
}

type Env<'a> = &'a (dyn Fn(&str) -> Option<String> + Sync);

fn path(env: Env) -> anyhow::Result<PathBuf> {
    let settings = Settings::path(&env);
    let settings = settings.context("the home directory is unknown: set DOCTOLIB_CONFIG")?;
    Ok(settings.with_file_name("blocklist.toml"))
}

impl Blocklist {
    /// The list, empty without a file.
    pub(crate) fn load(env: Env) -> anyhow::Result<Self> {
        let path = path(env)?;
        let text = match fs::read_to_string(&path) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            text => text.with_context(|| format!("cannot read {}", path.display()))?,
        };
        toml::from_str(&text).with_context(|| format!("{} is not valid", path.display()))
    }

    fn store(&self, env: Env) -> anyhow::Result<()> {
        settings::replace(&path(env)?, &toml::to_string(self)?)
    }

    /// The profiles that a search in `country` leaves out.
    pub(crate) fn slugs(&self, country: Country) -> Vec<String> {
        let here = |entry: &&Entry| Country::of_url(&entry.url).is_none_or(|own| own == country);
        let entries = self.blocked.iter().filter(here);
        entries
            .filter_map(|entry| profile_slug(&entry.url))
            .collect()
    }

    /// The entry for a profile with this address.
    fn position(&self, url: &str) -> Option<usize> {
        let wanted = (profile_slug(url)?, Country::of_url(url));
        let is = |entry: &Entry| {
            let country = Country::of_url(&entry.url);
            let same = wanted.1.is_none() || country.is_none() || country == wanted.1;
            same && profile_slug(&entry.url).as_ref() == Some(&wanted.0)
        };
        self.blocked.iter().position(is)
    }

    /// Says that a profile is blocked, for those who ask for it anyway.
    pub(crate) fn note(&self, url: &str) -> Option<String> {
        let entry = &self.blocked[self.position(url)?];
        let why = entry.note.as_ref();
        let why = why.map_or(String::new(), |note| format!(": {note}"));
        Some(format!("{} is on your blocklist{why}", entry.name))
    }
}

/// [`Blocklist::note`] of the stored list. One that cannot be read stops
/// nothing that works without it.
pub(crate) fn note(url: &str, env: Env) -> Option<String> {
    Blocklist::load(env).ok()?.note(url)
}

/// Blocks a profile, or changes its note. Reads the profile, so that only
/// what exists gets on the list.
pub(crate) async fn block(
    client: &Client,
    url: &str,
    note: Option<String>,
    env: Env<'_>,
) -> anyhow::Result<Entry> {
    let profile = client.profile(url).await?;
    let address = profile.url.split(['?', '#']).next().unwrap_or_default();
    let entry = Entry {
        url: address.to_owned(),
        name: profile.name,
        note: note.filter(|note| !note.trim().is_empty()),
    };
    let mut list = Blocklist::load(env)?;
    match list.position(&entry.url) {
        Some(at) => list.blocked[at] = entry.clone(),
        None => list.blocked.push(entry.clone()),
    }
    list.store(env)?;
    Ok(entry)
}

/// Takes a profile off the list.
pub(crate) fn unblock(url: &str, env: Env) -> anyhow::Result<Entry> {
    let mut list = Blocklist::load(env)?;
    let missing = || Error::NotFound(format!("{url:?} is not on your blocklist"));
    let entry = list.blocked.remove(list.position(url).ok_or_else(missing)?);
    list.store(env)?;
    Ok(entry)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_a_profile_by_its_address() {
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
