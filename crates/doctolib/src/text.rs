//! The results as text for a terminal.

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
    Address, ErrorBody, Keywords, Price, ProfileDetails, Search, SearchResult, SignedIn,
    VisitReason,
};

pub(crate) use booking::{appointments, booked, canceled, own, people, plan};
pub(crate) use documents::{documents, saved_files};
pub(crate) use slots::{earliest, slots};
pub(crate) use watch::{news, removed, saved, watches};

/// `text` without control characters, so that a text from Doctolib cannot
/// move the cursor or change the terminal.
pub(crate) fn clean(text: &str) -> String {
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
    if body.candidates.is_empty() {
        return Ok(());
    }
    let times = body.status == "slot_taken";
    let hint = if times {
        "Free times on that day:"
    } else {
        "Choose one by its number with --reason:"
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

pub(crate) fn keywords(result: &Keywords, out: &mut impl Write) -> anyhow::Result<()> {
    if result.keywords.is_empty() && result.profiles.is_empty() {
        writeln!(out, "No results.")?;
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

/// Says how many the blocklist leaves out, so that nobody misses them
/// without knowing why.
fn hidden(blocked: usize, out: &mut impl Write) -> anyhow::Result<()> {
    if blocked > 0 {
        let how = "use --no-block to include";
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
    let speciality = clean(&result.speciality.name);
    let place = clean(&result.place.name);
    let (total, page) = (result.total, result.page);
    writeln!(out, "{speciality}, {place}: {total} results, page {page}")?;
    if let Some(gender) = result.gender {
        let (count, name) = (result.results.len(), gender.name());
        writeln!(out, "only {name}: {count} on this page")?;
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

/// A price like `35 EUR`, `35 to 50 EUR` or `from 35 EUR`.
fn price(price: Option<Price>) -> Option<String> {
    let Price { from, to } = price?;
    Some(match to {
        Some(to) if to > from => format!("{from} to {to} EUR"),
        Some(_) => format!("{from} EUR"),
        None => format!("from {from} EUR"),
    })
}

fn practitioner(found: &SearchResult, out: &mut impl Write) -> anyhow::Result<()> {
    let title = join(&[Some(&found.name), found.speciality.as_deref()]);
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
    match &found.visit_reason {
        Some(reason) => {
            let regulars = (reason.new_patients == Some(false)).then_some("no new patients");
            let details = join(&[Some(&reason.name), price(reason.price).as_deref(), regulars]);
            writeln!(out, "  appointment type: {details}")?;
        }
        None => writeln!(out, "  no online booking")?,
    }
    if let Some(url) = &found.url {
        writeln!(out, "  {url}")?;
    }
    Ok(())
}

/// The day and the time of an appointment, like `2027-01-21 13:30`, of a
/// time like `2027-01-21T13:30:00.000+01:00`.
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
        "You were not signed in."
    };
    writeln!(out, "{text}")?;
    if result.password_removed {
        let text = "Removed the saved email and password from the keychain.";
        writeln!(out, "{text}")?;
    }
    Ok(())
}

/// Which new patients cannot book a kind of appointment in any calendar.
fn closed_to_new(reason: &VisitReason) -> Option<String> {
    let closed = |insurance: &Insurance| {
        let insured = reason.insurances.iter().any(|i| i == insurance.name());
        (insured || reason.insurances.is_empty())
            && reason.calendars(Some(*insurance), true, None).is_empty()
    };
    let all = [Insurance::Public, Insurance::Private];
    let names: Vec<_> = all.iter().filter(|i| closed(i)).map(|i| i.name()).collect();
    (!names.is_empty()).then(|| format!("no new patients ({})", names.join(", ")))
}

/// The ages that a kind of appointment is for, like `up to 18 years`. They can
/// differ between the insurances.
fn ages(reason: &VisitReason) -> Option<String> {
    let known = |name: &&str| {
        let all = &reason.insurances;
        all.is_empty() || all.iter().any(|one| one == name)
    };
    let names = [Insurance::Public, Insurance::Private].map(Insurance::name);
    let names = names.into_iter().filter(known);
    let ages: Vec<_> = names.map(|name| (name, ages_with(reason, name))).collect();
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

/// The ages for patients with one insurance.
fn ages_with(reason: &VisitReason, insurance: &str) -> Option<String> {
    let applies = |limit: &&AgeLimit| limit.insurance.as_deref().is_none_or(|i| i == insurance);
    let limits: Vec<_> = reason.ages.iter().filter(applies).collect();
    let every = |limit: &&AgeLimit| {
        let mut ids = reason.agenda_ids.iter();
        ids.all(|id| limit.agenda_ids.contains(id))
    };
    if !limits.iter().all(every) {
        return Some("age limits in some calendars".to_owned());
    }
    let from = limits.iter().filter_map(|limit| limit.from_months);
    let to = limits.iter().filter_map(|limit| limit.to_months);
    let from = from.max().map(|months| match months % 12 {
        0 => format!("from {}", counted(months / 12, "year")),
        _ => format!("from {}", counted(months, "month")),
    });
    let to = to.min().map(|months| match (months + 1) % 12 {
        0 => format!("up to {}", counted((months + 1) / 12 - 1, "year")),
        _ => format!("up to {}", counted(months, "month")),
    });
    let parts: Vec<String> = [from, to].into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// A line with a label, if there is something to say.
fn labeled(label: &str, text: &str, indent: &str, out: &mut impl Write) -> anyhow::Result<()> {
    if !text.is_empty() {
        writeln!(out, "{indent}{label}: {}", clean(text))?;
    }
    Ok(())
}

/// The start of a long text, in one line.
fn shortened(text: &str) -> String {
    const LENGTH: usize = 300;
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= LENGTH {
        return line;
    }
    let start: String = line.chars().take(LENGTH).collect();
    let words = start.rsplit_once(' ').map_or(&*start, |(words, _)| words);
    format!("{words} … (all of it with -o json)")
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
        for opening in &practice.opening_hours {
            let (day, ranges) = (opening.day.name(), opening.ranges.join(", "));
            writeln!(out, "    {day}  {}", clean(&ranges))?;
        }
        labeled("payment", &practice.payment.join(", "), "    ", out)?;
        labeled("stations", &practice.stations.join("; "), "    ", out)?;
        labeled("access", &practice.access.join(", "), "    ", out)?;
    }
    labeled("languages", &result.languages.join(", "), "  ", out)?;
    let website = result.website.as_deref().unwrap_or_default();
    labeled("website", website, "  ", out)?;
    let description = result.description.as_deref().unwrap_or_default();
    labeled("about", &shortened(description), "  ", out)?;
    let missing = result.details_missing.as_deref().unwrap_or_default();
    labeled("no opening hours and details", missing, "  ", out)?;
    writeln!(out, "\nbookable online:")?;
    for reason in &result.visit_reasons {
        let insurances = Some(reason.insurances.join(", ")).filter(|list| !list.is_empty());
        let insurances = insurances.map(|list| format!(" [{list}]"));
        let name = format!("{}{}", reason.name, insurances.unwrap_or_default());
        let closed = closed_to_new(reason);
        let price = price(reason.price);
        let ages = ages(reason);
        let details = [&Some(name), &ages, &price, &closed];
        let details = join(&details.map(Option::as_deref));
        writeln!(out, "  {}  {details}", reason.id)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use doctolib_core::model::{
        Appointments, Area, Closed, Keyword, MatchedReason, OwnAppointment, Place, Practice,
        Profile, VisitReason,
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
            speciality: Some("Zahnärztin".into()),
            gender: Some(doctolib_core::Gender::Female),
            address: street(),
            distance: Some(3.24),
            languages: vec!["de".into(), "en".into()],
            telehealth: false,
            sector: Some("contracted_1".into()),
            visit_reason: Some(MatchedReason {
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

    pub(super) fn town() -> Place {
        Place {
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

    pub(super) fn dentist() -> Keyword {
        Keyword {
            slug: "zahnmedizin".into(),
            name: "Zahnarzt".into(),
        }
    }

    #[test]
    fn prints_search_results() {
        let empty = SearchResult {
            name: "Praxis Beispiel".into(),
            speciality: None,
            gender: None,
            address: Address::default(),
            distance: None,
            languages: Vec::new(),
            sector: None,
            visit_reason: None,
            practice_id: None,
            url: None,
            ..erika()
        };
        let mut result = Search {
            speciality: dentist(),
            place: town(),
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
            text.contains("page 1\nonly female: 1 on this page\n"),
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
        let text = print(doctolib_core::Error::AmbiguousReason { candidates });
        let end = "several appointment types match\n\nChoose one by its number with --reason:\n  1 Kontrolle\n  \
                   2 Schmerzen\n";
        assert!(text.ends_with(end), "{text}");
        let candidates = vec!["2027-01-21T13:30:00.000+01:00".into()];
        let text = print(doctolib_core::Error::SlotTaken { candidates });
        assert_eq!(
            text,
            "error: that time is not available\n\nFree times on that day:\n  2027-01-21 13:30\n"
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
    fn names_the_ages() {
        let mut reason = VisitReason {
            id: 1,
            name: "Kontrolle".into(),
            insurances: Vec::new(),
            price: None,
            agenda_ids: vec![2],
            practice_ids: vec![3],
            closed: Vec::new(),
            closed_to_new: Vec::new(),
            ages: vec![limit(2, Some(1), None), limit(2, None, Some(8))],
        };
        let expected = "from 1 month up to 8 months";
        assert_eq!(ages(&reason).as_deref(), Some(expected));
        reason.ages = vec![limit(2, None, Some(227)), limit(2, None, Some(300))];
        assert_eq!(ages(&reason).as_deref(), Some("up to 18 years"));
        // Only for one insurance, and different for both.
        let only = |insurance: &str, from| AgeLimit {
            insurance: Some(insurance.into()),
            ..limit(2, Some(from), None)
        };
        reason.ages = vec![only("public", 216)];
        let expected = "from 18 years (public)";
        assert_eq!(ages(&reason).as_deref(), Some(expected));
        reason.ages.push(only("private", 72));
        let expected = "from 18 years (public), from 6 years (private)";
        assert_eq!(ages(&reason).as_deref(), Some(expected));
        reason.insurances = vec!["private".into()];
        assert_eq!(ages(&reason).as_deref(), Some("from 6 years"));
        reason.agenda_ids.push(3);
        let expected = "age limits in some calendars";
        assert_eq!(ages(&reason).as_deref(), Some(expected));
    }

    #[test]
    fn prints_profiles() {
        let result = ProfileDetails {
            details_missing: Some("Doctolib is unavailable".into()),
            on_request: false,
            id: Some(9),
            name: "Dr. Erika Muster".into(),
            speciality: Some("Zahnärztin".into()),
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
            visit_reasons: vec![
                VisitReason {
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
                    closed_to_new: vec![Closed {
                        insurance: Some("public".into()),
                        agenda_ids: vec![2],
                    }],
                    ages: vec![limit(2, Some(420), None)],
                },
                VisitReason {
                    id: 4,
                    name: "Beratung".into(),
                    insurances: Vec::new(),
                    price: None,
                    agenda_ids: vec![2],
                    practice_ids: vec![3],
                    closed: Vec::new(),
                    closed_to_new: Vec::new(),
                    ages: vec![limit(2, None, Some(227))],
                },
            ],
        };
        assert_eq!(
            printed(|out| profile(&result, out)),
            format!(
                "Dr. Erika Muster, Zahnärztin\n  https://www.doctolib.de/x\n  \
             Praxis Muster, Musterweg 1, 12345 Musterstadt\n    mon  08:00-12:00, 14:00-18:00\n    \
             payment: card\n    stations: U Musterplatz (U6)\n    \
             access: Erdgeschoss, Barrierefreier Zugang\n  languages: de, en\n  \
             about: Wort {}… (all of it with -o json)\n  \
             no opening hours and details: Doctolib is unavailable\n\
             \nbookable online:\n  1  Kontrolle [private, public], from 35 years, 35 to 50.5 EUR, no new patients (public)\n  4  Beratung, up to 18 years\n",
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
            speciality: Some("Zahnärztin".into()),
            substitute: Some("Dr. Max Beispiel".into()),
            visit_reason: Some("Kontrolle".into()),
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
            more: true,
        };
        assert_eq!(
            printed(|out| appointments(&result, out)),
            "Confirmed:\n\n  2027-01-21 13:30, canceled\n  Dr. Erika Muster, Zahnärztin\n    \
             substitute: Dr. Max Beispiel\n    Kontrolle\n    for Mia Muster\n    \
             Musterweg 1, 12345 Musterstadt\n    https://www.doctolib.de/x\n\nThere are more appointments on the website.\n"
        );
        let text = printed(|out| booked(&result.confirmed[0], out));
        assert!(text.starts_with("Booked:\n"), "{text}");
        result.confirmed[0].pending = true;
        let text = printed(|out| booked(&result.confirmed[0], out));
        let expected = "Booked (the practice still has to confirm it):\n";
        assert!(text.starts_with(expected), "{text}");
        result.confirmed.clear();
        result.more = false;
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
        assert_eq!(out(false), "You were not signed in.\n");
    }
}
