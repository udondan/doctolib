//! Plain text output for the terminal.

mod booking;
mod documents;
mod slots;
mod watch;

use std::io::Write;

use crate::account::SignedOut;
use crate::blocklist::{Blocklist, Entry};
use doctolib_core::Insurance;
use doctolib_core::age::{AgeLimit, counted};
use doctolib_core::model::{
    Address, AppointmentType, ErrorBody, Lookup, Price, ProfileDetails, Search, SearchResult,
    SignedIn,
};

pub(crate) use booking::{appointments, booked, canceled, own, people, plan};
pub(crate) use documents::{documents, saved_files};
pub(crate) use slots::{earliest, slots};
pub(crate) use watch::{news, removed, saved, watches};

/// Removes control characters, so that text from Doctolib can't move the
/// cursor or change terminal settings.
pub(crate) fn clean(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

/// Joins the non-empty parts with commas.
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
    if body.candidates.is_empty() {
        return Ok(());
    }
    let times = body.status == "slot_taken";
    let hint = if times {
        "Available that day:"
    } else {
        "Choose one with --type:"
    };
    writeln!(out, "\n{hint}")?;
    for candidate in &body.candidates {
        let candidate = if times {
            minute(candidate)
        } else {
            clean(candidate)
        };
        writeln!(out, "  {candidate}")?;
    }
    Ok(())
}

pub(crate) fn lookup(result: &Lookup, out: &mut impl Write) -> anyhow::Result<()> {
    if result.specialties.is_empty() && result.profiles.is_empty() {
        writeln!(out, "No results.")?;
    }
    for keyword in &result.specialties {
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

/// Mentions results hidden by the blocklist, so that users don't wonder where
/// they went.
fn hidden(blocked: usize, out: &mut impl Write) -> anyhow::Result<()> {
    if blocked > 0 {
        let how = "use --include-blocked to show";
        writeln!(out, "Hidden by your blocklist: {blocked} ({how})")?;
    }
    Ok(())
}

fn entry(entry: &Entry, out: &mut impl Write) -> anyhow::Result<()> {
    writeln!(out, "{}\n  {}", clean(&entry.name), clean(&entry.url))?;
    if let Some(note) = &entry.note {
        writeln!(out, "  note: {}", clean(note))?;
    }
    Ok(())
}

pub(crate) fn blocklist(list: &Blocklist, out: &mut impl Write) -> anyhow::Result<()> {
    if list.blocked.is_empty() {
        writeln!(out, "Your blocklist is empty.")?;
    }
    for found in &list.blocked {
        entry(found, out)?;
    }
    Ok(())
}

pub(crate) fn blocked(result: &Entry, out: &mut impl Write) -> anyhow::Result<()> {
    writeln!(out, "Blocked: {}", clean(&result.name))?;
    Ok(())
}

pub(crate) fn unblocked(result: &Entry, out: &mut impl Write) -> anyhow::Result<()> {
    writeln!(out, "Unblocked: {}", clean(&result.name))?;
    Ok(())
}

pub(crate) fn search(result: &Search, out: &mut impl Write) -> anyhow::Result<()> {
    let specialty = clean(&result.specialty.name);
    let place = clean(&result.location.name);
    let (total, page) = (result.total, result.page);
    let results = if total == 1 { "result" } else { "results" };
    writeln!(out, "{specialty}, {place}: {total} {results}, page {page}")?;
    if let Some(gender) = result.gender {
        let (count, name) = (result.results.len(), gender.name());
        writeln!(out, "{name} only: {count} on this page")?;
    }
    if let Some(radius) = result.radius {
        let count = result.results.len();
        writeln!(out, "within {radius} km: {count} on this page")?;
    }
    hidden(result.blocked, out)?;
    for found in &result.results {
        writeln!(out)?;
        practitioner(found, out)?;
    }
    Ok(())
}

/// Formats a price, e.g. `35 EUR`, `35 to 50 EUR` or `from 35 EUR`.
fn price(price: Option<Price>) -> Option<String> {
    let Price { from, to } = price?;
    Some(match to {
        Some(to) if to > from => format!("{from} to {to} EUR"),
        Some(_) => format!("{from} EUR"),
        None => format!("from {from} EUR"),
    })
}

fn practitioner(found: &SearchResult, out: &mut impl Write) -> anyhow::Result<()> {
    let title = join(&[Some(&found.name), found.specialty.as_deref()]);
    writeln!(out, "{title}")?;
    let place = address(&found.address);
    let distance = found.distance.map(|km| format!("({km:.1} km)"));
    let place = format!("{place} {}", distance.unwrap_or_default());
    if !place.trim().is_empty() {
        writeln!(out, "  {}", place.trim())?;
    }
    if !found.languages.is_empty() {
        writeln!(out, "  languages: {}", clean(&found.languages.join(", ")))?;
    }
    if let Some(sector) = &found.sector {
        writeln!(out, "  sector: {}", clean(sector).replace('_', " "))?;
    }
    match &found.appointment_type {
        Some(kind) => {
            let regulars = (kind.new_patients == Some(false)).then_some("no new patients");
            let details = join(&[Some(&kind.name), price(kind.price).as_deref(), regulars]);
            writeln!(out, "  appointment type: {details}")?;
        }
        None => writeln!(out, "  no online booking")?,
    }
    if let Some(url) = &found.url {
        writeln!(out, "  {url}")?;
    }
    Ok(())
}

/// Formats a start time as `2027-01-21 13:30`, given a timestamp such as
/// `2027-01-21T13:30:00.000+01:00`.
fn minute(time: &str) -> String {
    clean(time).replace('T', " ").chars().take(16).collect()
}

pub(crate) fn signed_in(_: &SignedIn, out: &mut impl Write) -> anyhow::Result<()> {
    writeln!(out, "Signed in.")?;
    Ok(())
}

pub(crate) fn signed_out(result: &SignedOut, out: &mut impl Write) -> anyhow::Result<()> {
    let text = if result.removed {
        "Signed out."
    } else {
        "You weren't signed in."
    };
    writeln!(out, "{text}")?;
    if result.password_removed {
        let text = "Removed your saved email and password from the keychain.";
        writeln!(out, "{text}")?;
    }
    Ok(())
}

/// Which insurance types an appointment type doesn't accept for new patients.
fn closed_to_new_patients(kind: &AppointmentType) -> Option<String> {
    let closed = |insurance: &Insurance| {
        let insured = kind.insurances.iter().any(|i| i == insurance.name());
        (insured || kind.insurances.is_empty())
            && kind.calendars(Some(*insurance), true, None).is_empty()
    };
    let all = [Insurance::Public, Insurance::Private];
    let names: Vec<_> = all.iter().filter(|i| closed(i)).map(|i| i.name()).collect();
    (!names.is_empty()).then(|| format!("no new patients ({})", names.join(", ")))
}

/// Formats the age limits of an appointment type, e.g. `up to 18 years`. They
/// may depend on the insurance.
fn ages(kind: &AppointmentType) -> Option<String> {
    let known = |name: &&str| {
        let all = &kind.insurances;
        all.is_empty() || all.iter().any(|one| one == name)
    };
    let names = [Insurance::Public, Insurance::Private].map(Insurance::name);
    let names = names.into_iter().filter(known);
    let ages: Vec<_> = names.map(|name| (name, ages_with(kind, name))).collect();
    let (_, first) = ages.first()?;
    if ages.iter().all(|(_, text)| text == first) {
        return first.clone();
    }
    let ages = ages.iter().filter_map(|(name, text)| {
        let text = text.as_ref()?;
        Some(format!("{text} ({name})"))
    });
    Some(ages.collect::<Vec<_>>().join(", "))
}

/// Formats the age limits for one insurance type.
fn ages_with(kind: &AppointmentType, insurance: &str) -> Option<String> {
    let applies = |limit: &&AgeLimit| limit.insurance.as_deref().is_none_or(|i| i == insurance);
    let limits: Vec<_> = kind.ages.iter().filter(applies).collect();
    let every = |limit: &&AgeLimit| {
        let mut ids = kind.agenda_ids.iter();
        ids.all(|id| limit.agenda_ids.contains(id))
    };
    if !limits.iter().all(every) {
        return Some("age limits in some calendars".to_owned());
    }
    let from = limits.iter().filter_map(|limit| limit.from_months);
    let to = limits.iter().filter_map(|limit| limit.to_months);
    let from = from.max().map(|months| match months % 12 {
        0 => counted(months / 12, "year"),
        _ => counted(months, "month"),
    });
    let to = to.min().map(|months| match (months + 1) % 12 {
        0 => counted((months + 1) / 12 - 1, "year"),
        _ => counted(months, "month"),
    });
    match (from, to) {
        (Some(from), Some(to)) => Some(format!("{from} to {to}")),
        (Some(from), None) => Some(format!("{from} and older")),
        (None, Some(to)) => Some(format!("up to {to}")),
        (None, None) => None,
    }
}

/// Prints a line with a label, unless the text is empty.
fn labeled(label: &str, text: &str, indent: &str, out: &mut impl Write) -> anyhow::Result<()> {
    if !text.is_empty() {
        writeln!(out, "{indent}{label}: {}", clean(text))?;
    }
    Ok(())
}

/// Shortens a long text to fit on one line.
fn shortened(text: &str) -> String {
    const LENGTH: usize = 300;
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= LENGTH {
        return line;
    }
    let start: String = line.chars().take(LENGTH).collect();
    let words = start.rsplit_once(' ').map_or(&*start, |(words, _)| words);
    format!("{words} … (use -o json for the full text)")
}

pub(crate) fn profile(result: &ProfileDetails, out: &mut impl Write) -> anyhow::Result<()> {
    let title = join(&[Some(&result.name), result.specialty.as_deref()]);
    writeln!(out, "{title}\n  {}", result.url)?;
    for practice in &result.practices {
        let place = address(&practice.address);
        let details = [
            practice.name.as_deref(),
            Some(&*place),
            practice.phone.as_deref(),
        ];
        writeln!(out, "  {}", join(&details))?;
        for opening in &practice.opening_hours {
            let (day, ranges) = (opening.day.name(), opening.ranges.join(", "));
            writeln!(out, "    {day}  {}", clean(&ranges))?;
        }
        labeled("payment", &practice.payment.join(", "), "    ", out)?;
        labeled("transit", &practice.stations.join("; "), "    ", out)?;
        labeled("access", &practice.access.join(", "), "    ", out)?;
    }
    labeled("languages", &result.languages.join(", "), "  ", out)?;
    let website = result.website.as_deref().unwrap_or_default();
    labeled("website", website, "  ", out)?;
    let description = result.description.as_deref().unwrap_or_default();
    labeled("about", &shortened(description), "  ", out)?;
    let missing = result.details_error.as_deref().unwrap_or_default();
    labeled(
        "opening hours and other details not available",
        missing,
        "  ",
        out,
    )?;
    writeln!(out, "\nAppointment types:")?;
    for kind in &result.appointment_types {
        let insurances = Some(kind.insurances.join(", ")).filter(|list| !list.is_empty());
        let insurances = insurances.map(|list| format!(" [{list}]"));
        let name = format!("{}{}", kind.name, insurances.unwrap_or_default());
        let closed = closed_to_new_patients(kind);
        let price = price(kind.price);
        let ages = ages(kind);
        let details = [&Some(name), &ages, &price, &closed];
        let details = join(&details.map(Option::as_deref));
        writeln!(out, "  {}  {details}", kind.id)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use doctolib_core::model::{
        AppointmentType, Appointments, Area, Closed, Location, MatchedType, OwnAppointment,
        Practice, Profile, SpecialtyName,
    };

    use super::*;

    #[test]
    fn prints_names_without_control_characters() {
        let result = Lookup {
            specialties: vec![SpecialtyName {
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
        lookup(&result, &mut out).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "zahnmedizin  Zahn[31marzt\n\
             \nDr. Erika Muster, Zahnärztin, Musterstadt\n  https://www.doctolib.de/x\n\
             \nPraxis Beispiel\n"
        );
    }

    #[test]
    fn reports_no_results() {
        let result = Lookup {
            specialties: Vec::new(),
            profiles: Vec::new(),
        };
        let mut out = Vec::new();
        lookup(&result, &mut out).unwrap();
        assert_eq!(out, b"No results.\n");
    }

    pub(super) fn printed(write: impl FnOnce(&mut Vec<u8>) -> anyhow::Result<()>) -> String {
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

    pub(super) fn erika() -> SearchResult {
        SearchResult {
            name: "Dr. Erika Muster".into(),
            specialty: Some("Zahnärztin".into()),
            gender: Some(doctolib_core::Gender::Female),
            address: street(),
            distance: Some(3.24),
            languages: vec!["de".into(), "en".into()],
            telehealth: false,
            sector: Some("contracted_1".into()),
            appointment_type: Some(MatchedType {
                id: 1,
                name: "Kontrolle".into(),
                new_patients: Some(false),
                price: Some(Price {
                    from: 35.0,
                    to: Some(35.0),
                }),
                agenda_ids: vec![2],
            }),
            practice_id: Some(3),
            url: Some("https://www.doctolib.de/x".into()),
        }
    }

    pub(super) fn town() -> Location {
        Location {
            name: "Musterstadt".into(),
            town: "Musterstadt".into(),
            latitude: 50.1,
            longitude: 8.1,
            area: Area {
                south: 50.0,
                north: 50.2,
                west: 8.0,
                east: 8.2,
            },
        }
    }

    pub(super) fn dentist() -> SpecialtyName {
        SpecialtyName {
            slug: "zahnmedizin".into(),
            name: "Zahnarzt".into(),
        }
    }

    #[test]
    fn prints_search_results() {
        let empty = SearchResult {
            name: "Praxis Beispiel".into(),
            specialty: None,
            gender: None,
            address: Address::default(),
            distance: None,
            languages: Vec::new(),
            sector: None,
            appointment_type: None,
            practice_id: None,
            url: None,
            ..erika()
        };
        let mut result = Search {
            specialty: dentist(),
            location: town(),
            total: 2,
            page: 1,
            gender: None,
            radius: None,
            blocked: 0,
            results: vec![erika(), empty],
        };
        assert_eq!(
            printed(|out| search(&result, out)),
            "Zahnarzt, Musterstadt: 2 results, page 1\n\
             \nDr. Erika Muster, Zahnärztin\n  Musterweg 1, 12345 Musterstadt (3.2 km)\n  \
             languages: de, en\n  \
             sector: contracted 1\n  \
             appointment type: Kontrolle, 35 EUR, no new patients\n  \
             https://www.doctolib.de/x\n\
             \nPraxis Beispiel\n  no online booking\n"
        );
        result.gender = Some(doctolib_core::Gender::Female);
        result.results.pop();
        let text = printed(|out| search(&result, out));
        assert!(
            text.contains("page 1\nfemale only: 1 on this page\n"),
            "{text}"
        );
        result.radius = Some(10);
        let text = printed(|out| search(&result, out));
        assert!(text.contains("\nwithin 10 km: 1 on this page\n"), "{text}");
    }

    #[test]
    fn prints_the_blocklist() {
        let mut list = Blocklist::default();
        let text = printed(|out| blocklist(&list, out));
        assert_eq!(text, "Your blocklist is empty.\n");
        list.blocked.push(Entry {
            url: "https://www.doctolib.de/x".into(),
            name: "Praxis Muster".into(),
            note: Some("Botox".into()),
        });
        list.blocked.push(Entry {
            url: "https://www.doctolib.de/y".into(),
            name: "Praxis Beispiel".into(),
            note: None,
        });
        let text = printed(|out| blocklist(&list, out));
        let expected = "Praxis Muster\n  https://www.doctolib.de/x\n  note: Botox\n\
                        Praxis Beispiel\n  https://www.doctolib.de/y\n";
        assert_eq!(text, expected);
    }

    #[test]
    fn prints_choices_one_per_line() {
        let print = |found: doctolib_core::Error| printed(|out| error(&found.body(), out));
        let candidates = vec!["1 Kontrolle".into(), "2 Schmerzen".into()];
        let text = print(doctolib_core::Error::AmbiguousType { candidates });
        let end = "more than one appointment type matches\n\nChoose one with --type:\n  1 \
                   Kontrolle\n  2 Schmerzen\n";
        assert!(text.ends_with(end), "{text}");
        let candidates = vec!["2027-01-21T13:30:00.000+01:00".into()];
        let text = print(doctolib_core::Error::SlotTaken { candidates });
        assert_eq!(
            text,
            "error: that slot isn't available\n\nAvailable that day:\n  2027-01-21 13:30\n"
        );
    }

    #[test]
    fn prints_prices() {
        let shown = |from, to| price(Some(Price { from, to }));
        assert_eq!(shown(35.0, None).as_deref(), Some("from 35 EUR"));
        assert_eq!(price(None), None);
    }

    fn limit(calendar: u64, from_months: Option<u32>, to_months: Option<u32>) -> AgeLimit {
        AgeLimit {
            insurance: None,
            agenda_ids: vec![calendar],
            from_months,
            to_months,
        }
    }

    #[test]
    fn formats_age_limits() {
        let mut kind = AppointmentType {
            id: 1,
            name: "Kontrolle".into(),
            insurances: Vec::new(),
            price: None,
            agenda_ids: vec![2],
            practice_ids: vec![3],
            closed: Vec::new(),
            closed_to_new_patients: Vec::new(),
            ages: vec![limit(2, Some(1), None), limit(2, None, Some(8))],
        };
        let expected = "1 month to 8 months";
        assert_eq!(ages(&kind).as_deref(), Some(expected));
        kind.ages = vec![limit(2, None, Some(227)), limit(2, None, Some(300))];
        assert_eq!(ages(&kind).as_deref(), Some("up to 18 years"));
        // A limit for one insurance only, then different limits for both.
        let only = |insurance: &str, from| AgeLimit {
            insurance: Some(insurance.into()),
            ..limit(2, Some(from), None)
        };
        kind.ages = vec![only("public", 216)];
        let expected = "18 years and older (public)";
        assert_eq!(ages(&kind).as_deref(), Some(expected));
        kind.ages.push(only("private", 72));
        let expected = "18 years and older (public), 6 years and older (private)";
        assert_eq!(ages(&kind).as_deref(), Some(expected));
        kind.insurances = vec!["private".into()];
        assert_eq!(ages(&kind).as_deref(), Some("6 years and older"));
        kind.agenda_ids.push(3);
        let expected = "age limits in some calendars";
        assert_eq!(ages(&kind).as_deref(), Some(expected));
    }

    #[test]
    fn prints_profiles() {
        let result = ProfileDetails {
            details_error: Some("Doctolib is unavailable".into()),
            on_request: false,
            id: Some(9),
            name: "Dr. Erika Muster".into(),
            specialty: Some("Zahnärztin".into()),
            url: "https://www.doctolib.de/x".into(),
            practices: vec![Practice {
                ids: vec![3],
                name: Some("Praxis Muster".into()),
                address: street(),
                phone: None,
                payment: vec!["card".into()],
                opening_hours: vec![doctolib_core::model::Opening {
                    day: doctolib_core::Weekday::Mon,
                    ranges: vec!["08:00-12:00".into(), "14:00-18:00".into()],
                }],
                stations: vec!["U Musterplatz (U6)".into()],
                access: vec!["Erdgeschoss".into(), "Barrierefreier Zugang".into()],
            }],
            languages: vec!["de".into(), "en".into()],
            website: None,
            description: Some("Wort ".repeat(80)),
            appointment_types: vec![
                AppointmentType {
                    id: 1,
                    name: "Kontrolle".into(),
                    insurances: vec!["private".into(), "public".into()],
                    price: Some(Price {
                        from: 35.0,
                        to: Some(50.5),
                    }),
                    agenda_ids: vec![2],
                    practice_ids: vec![3],
                    closed: Vec::new(),
                    closed_to_new_patients: vec![Closed {
                        insurance: Some("public".into()),
                        agenda_ids: vec![2],
                    }],
                    ages: vec![limit(2, Some(420), None)],
                },
                AppointmentType {
                    id: 4,
                    name: "Beratung".into(),
                    insurances: Vec::new(),
                    price: None,
                    agenda_ids: vec![2],
                    practice_ids: vec![3],
                    closed: Vec::new(),
                    closed_to_new_patients: Vec::new(),
                    ages: vec![limit(2, None, Some(227))],
                },
            ],
        };
        assert_eq!(
            printed(|out| profile(&result, out)),
            format!(
                "Dr. Erika Muster, Zahnärztin\n  https://www.doctolib.de/x\n  \
             Praxis Muster, Musterweg 1, 12345 Musterstadt\n    mon  08:00-12:00, 14:00-18:00\n    \
             payment: card\n    transit: U Musterplatz (U6)\n    \
             access: Erdgeschoss, Barrierefreier Zugang\n  languages: de, en\n  \
             about: Wort {}… (use -o json for the full text)\n  \
             opening hours and other details not available: Doctolib is unavailable\n\
             \nAppointment types:\n  1  Kontrolle [private, public], 35 years and older, 35 to 50.5 EUR, no new patients (public)\n  4  Beratung, up to 18 years\n",
                "Wort ".repeat(59)
            )
        );
    }

    #[test]
    fn prints_own_appointments() {
        let full = OwnAppointment {
            id: None,
            start: "2027-01-21T13:30:00.000+01:00".into(),
            end: None,
            practitioner: "Dr. Erika Muster".into(),
            specialty: Some("Zahnärztin".into()),
            substitute: Some("Dr. Max Beispiel".into()),
            appointment_type: Some("Kontrolle".into()),
            patient: Some("Mia Muster".into()),
            address: Some(street()),
            canceled: true,
            pending: false,
            url: Some("https://www.doctolib.de/x".into()),
        };
        let mut result = Appointments {
            confirmed: vec![full],
            pending: Vec::new(),
            past: Vec::new(),
            has_more: true,
        };
        assert_eq!(
            printed(|out| appointments(&result, out)),
            "Confirmed:\n\n  2027-01-21 13:30, canceled\n  Dr. Erika Muster, Zahnärztin\n    \
             substitute: Dr. Max Beispiel\n    Kontrolle\n    for Mia Muster\n    \
             Musterweg 1, 12345 Musterstadt\n    https://www.doctolib.de/x\n\nYou have more upcoming appointments on the website.\n"
        );
        let text = printed(|out| booked(&result.confirmed[0], out));
        assert!(text.starts_with("Booked:\n"), "{text}");
        result.confirmed[0].pending = true;
        let text = printed(|out| booked(&result.confirmed[0], out));
        let expected = "Booked (still to be confirmed by the practice):\n";
        assert!(text.starts_with(expected), "{text}");
        result.confirmed.clear();
        result.has_more = false;
        let text = printed(|out| appointments(&result, out));
        assert_eq!(text, "No appointments.\n");
    }

    #[test]
    fn prints_the_sign_in() {
        let done = SignedIn { signed_in: true };
        assert_eq!(printed(|out| signed_in(&done, out)), "Signed in.\n");
        let out = |removed| {
            let password_removed = false;
            let result = SignedOut {
                removed,
                password_removed,
            };
            printed(|out| signed_out(&result, out))
        };
        assert_eq!(out(true), "Signed out.\n");
        assert_eq!(out(false), "You weren't signed in.\n");
    }
}
