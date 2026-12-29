//! The results as text for a terminal.

use std::io::Write;

use doctolib_core::model::{Address, ErrorBody, Keywords, ProfileDetails, Search};

/// `text` without control characters, so that a text from Doctolib cannot
/// move the cursor or change the terminal.
fn clean(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

/// The parts that exist, separated by commas.
fn join(parts: &[Option<&str>]) -> String {
    let parts = parts.iter().flatten().filter(|part| !part.is_empty());
    parts.map(|part| clean(part)).collect::<Vec<_>>().join(", ")
}

fn address(address: &Address) -> String {
    let town = [address.zipcode.as_deref(), address.city.as_deref()];
    let town: Vec<&str> = town.into_iter().flatten().collect();
    join(&[address.street.as_deref(), Some(&town.join(" "))])
}

pub(crate) fn error(body: &ErrorBody, out: &mut impl Write) -> anyhow::Result<()> {
    writeln!(out, "error: {}", clean(&body.error))?;
    Ok(())
}

pub(crate) fn keywords(result: &Keywords, out: &mut impl Write) -> anyhow::Result<()> {
    if result.keywords.is_empty() && result.profiles.is_empty() {
        writeln!(out, "nothing found")?;
    }
    for keyword in &result.keywords {
        writeln!(out, "{}  {}", clean(&keyword.slug), clean(&keyword.name))?;
    }
    for profile in &result.profiles {
        let details = [
            Some(&*profile.name),
            profile.kind.as_deref(),
            profile.city.as_deref(),
        ];
        writeln!(out, "\n{}", join(&details))?;
        if let Some(url) = &profile.url {
            writeln!(out, "  {url}")?;
        }
    }
    Ok(())
}

pub(crate) fn search(result: &Search, out: &mut impl Write) -> anyhow::Result<()> {
    let speciality = clean(&result.speciality.name);
    let place = clean(&result.place.name);
    let (total, page) = (result.total, result.page);
    writeln!(out, "{speciality}, {place}: {total} results, page {page}")?;
    for found in &result.results {
        let title = join(&[Some(&found.name), found.speciality.as_deref()]);
        writeln!(out, "\n{title}")?;
        let place = address(&found.address);
        if !place.is_empty() {
            writeln!(out, "  {place}")?;
        }
        if !found.languages.is_empty() {
            writeln!(out, "  languages: {}", clean(&found.languages.join(", ")))?;
        }
        match &found.visit_reason {
            Some(reason) => {
                let regulars = (reason.new_patients == Some(false)).then_some("no new patients");
                let details = join(&[Some(&reason.name), regulars]);
                writeln!(out, "  books: {details}")?;
            }
            None => writeln!(out, "  no online booking")?,
        }
        if let Some(url) = &found.url {
            writeln!(out, "  {url}")?;
        }
    }
    Ok(())
}

pub(crate) fn profile(result: &ProfileDetails, out: &mut impl Write) -> anyhow::Result<()> {
    let title = join(&[Some(&result.name), result.speciality.as_deref()]);
    writeln!(out, "{title}\n  {}", result.url)?;
    for practice in &result.practices {
        let place = address(&practice.address);
        let details = [
            practice.name.as_deref(),
            Some(&*place),
            practice.phone.as_deref(),
        ];
        writeln!(out, "  {}", join(&details))?;
    }
    writeln!(out, "\nbookable online:")?;
    for reason in &result.visit_reasons {
        let insurances = clean(&reason.insurances.join(", "));
        let (id, name) = (reason.id, clean(&reason.name));
        writeln!(out, "  {id}  {name} [{insurances}]")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use doctolib_core::model::{
        Area, Keyword, MatchedReason, Place, Practice, Profile, SearchResult, VisitReason,
    };

    use super::*;

    #[test]
    fn prints_keywords_without_control_characters() {
        let result = Keywords {
            keywords: vec![Keyword {
                slug: "zahnmedizin".into(),
                name: "Zahn\u{1b}[31marzt".into(),
            }],
            profiles: vec![
                Profile {
                    name: "Dr. Erika Muster".into(),
                    kind: Some("Zahnärztin".into()),
                    city: Some("Musterstadt".into()),
                    url: Some("https://www.doctolib.de/x".into()),
                },
                Profile {
                    name: "Praxis Beispiel".into(),
                    kind: None,
                    city: None,
                    url: None,
                },
            ],
        };
        let mut out = Vec::new();
        keywords(&result, &mut out).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "zahnmedizin  Zahn[31marzt\n\
             \nDr. Erika Muster, Zahnärztin, Musterstadt\n  https://www.doctolib.de/x\n\
             \nPraxis Beispiel\n"
        );
    }

    #[test]
    fn says_that_nothing_was_found() {
        let result = Keywords {
            keywords: Vec::new(),
            profiles: Vec::new(),
        };
        let mut out = Vec::new();
        keywords(&result, &mut out).unwrap();
        assert_eq!(out, b"nothing found\n");
    }

    fn printed(write: impl FnOnce(&mut Vec<u8>) -> anyhow::Result<()>) -> String {
        let mut out = Vec::new();
        write(&mut out).unwrap();
        String::from_utf8(out).unwrap()
    }

    fn street() -> Address {
        Address {
            street: Some("Musterweg 1".into()),
            zipcode: Some("12345".into()),
            city: Some("Musterstadt".into()),
        }
    }

    #[test]
    fn prints_search_results() {
        let area = Area {
            south: 50.0,
            north: 50.2,
            west: 8.0,
            east: 8.2,
        };
        let full = SearchResult {
            name: "Dr. Erika Muster".into(),
            speciality: Some("Zahnärztin".into()),
            address: street(),
            languages: vec!["de".into(), "en".into()],
            telehealth: false,
            visit_reason: Some(MatchedReason {
                id: 1,
                name: "Kontrolle".into(),
                new_patients: Some(false),
                agenda_ids: vec![2],
            }),
            practice_id: Some(3),
            url: Some("https://www.doctolib.de/x".into()),
        };
        let empty = SearchResult {
            name: "Praxis Beispiel".into(),
            speciality: None,
            address: Address::default(),
            languages: Vec::new(),
            visit_reason: None,
            practice_id: None,
            url: None,
            ..full.clone()
        };
        let result = Search {
            speciality: Keyword {
                slug: "zahnmedizin".into(),
                name: "Zahnarzt".into(),
            },
            place: Place {
                name: "Musterstadt".into(),
                town: "Musterstadt".into(),
                latitude: 50.1,
                longitude: 8.1,
                area,
            },
            total: 2,
            page: 1,
            results: vec![full, empty],
        };
        assert_eq!(
            printed(|out| search(&result, out)),
            "Zahnarzt, Musterstadt: 2 results, page 1\n\
             \nDr. Erika Muster, Zahnärztin\n  Musterweg 1, 12345 Musterstadt\n  \
             languages: de, en\n  \
             books: Kontrolle, no new patients\n  \
             https://www.doctolib.de/x\n\
             \nPraxis Beispiel\n  no online booking\n"
        );
    }

    #[test]
    fn prints_profiles() {
        let result = ProfileDetails {
            name: "Dr. Erika Muster".into(),
            speciality: Some("Zahnärztin".into()),
            url: "https://www.doctolib.de/x".into(),
            practices: vec![Practice {
                ids: vec![3],
                name: Some("Praxis Muster".into()),
                address: street(),
                phone: None,
            }],
            visit_reasons: vec![VisitReason {
                id: 1,
                name: "Kontrolle".into(),
                insurances: vec!["private".into(), "public".into()],
                agenda_ids: vec![2],
                practice_ids: vec![3],
            }],
        };
        assert_eq!(
            printed(|out| profile(&result, out)),
            "Dr. Erika Muster, Zahnärztin\n  https://www.doctolib.de/x\n  \
             Praxis Muster, Musterweg 1, 12345 Musterstadt\n\
             \nbookable online:\n  1  Kontrolle [private, public]\n"
        );
    }
}
