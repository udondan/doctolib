//! Finds specialties, practitioners and practices by name.

use serde::Deserialize;
use serde_json::json;

use crate::model::{Lookup, Profile, SpecialtyName};
use crate::{Client, Error, tr};

const PATH: &str = "/patient-health-search/api/v1/autocomplete";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Answer {
    search_entries: Vec<Entry>,
    profiles: Vec<Suggestion>,
}

#[derive(Deserialize)]
struct Entry {
    slug: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Suggestion {
    title: Option<String>,
    first_name: Option<String>,
    name: Option<String>,
    #[serde(rename = "speciality")]
    specialty: Option<String>,
    organization_status: Option<String>,
    city: Option<String>,
    link: Option<String>,
}

/// Joins the parts of a name that are present, normalizing whitespace.
pub(crate) fn full_name(parts: &[Option<String>]) -> String {
    let words = parts.iter().flatten().flat_map(|p| p.split_whitespace());
    words.collect::<Vec<_>>().join(" ")
}

impl Client {
    /// Resolves a link from Doctolib. Returns `None` if it points to another
    /// site.
    pub(crate) fn url(&self, link: &str) -> Option<String> {
        self.doctolib.page(link).map(Into::into)
    }

    /// Finds the specialties, practitioners and practices matching `text`.
    pub async fn lookup(&self, text: &str) -> Result<Lookup, Error> {
        let text = text.trim();
        if text.is_empty() {
            return Err(Error::InvalidInput(tr!(
                en: "the search text is empty",
                de: "Der Suchtext ist leer",
                fr: "le texte à rechercher est vide",
                it: "il testo da cercare è vuoto",
            )));
        }
        let answer: Answer = self
            .doctolib
            .post(PATH, &[], &json!({ "query": text }))
            .await?;
        let specialties = answer
            .search_entries
            .into_iter()
            .map(|entry| SpecialtyName {
                slug: entry.slug,
                name: entry.name,
            });
        let profiles = answer.profiles.into_iter().map(|profile| Profile {
            name: full_name(&[profile.title, profile.first_name, profile.name]),
            kind: profile.specialty.or(profile.organization_status),
            city: profile.city,
            url: profile.link.and_then(|link| self.url(&link)),
        });
        Ok(Lookup {
            specialties: specialties.collect(),
            profiles: profiles.collect(),
        })
    }
}
