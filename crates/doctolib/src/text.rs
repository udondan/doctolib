//! The results as text for a terminal.

use std::io::Write;

use crate::account::SignedOut;
use crate::booking::Canceled;
use doctolib_core::model::{
    Address, Appointments, BookingPlan, Earliest, ErrorBody, Keywords, OwnAppointment, Price,
    ProfileDetails, Search, SearchResult, SignedIn, Slots,
};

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
    if let Some(gender) = result.gender {
        let (count, name) = (result.results.len(), gender.name());
        writeln!(out, "only {name}: {count} on this page")?;
    }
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
    if !place.is_empty() {
        writeln!(out, "  {place}")?;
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
            writeln!(out, "  books: {details}")?;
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

pub(crate) fn slots(result: &Slots, out: &mut impl Write) -> anyhow::Result<()> {
    let (name, reason) = (&result.name, &result.visit_reason.name);
    writeln!(out, "{}", join(&[Some(name), Some(reason)]))?;
    for time in &result.slots {
        writeln!(out, "  {}", minute(time))?;
    }
    if result.slots.is_empty() {
        let (from, days) = (result.from, result.days);
        let why = if result.not_yet_open {
            "not open for booking yet"
        } else {
            "nothing free"
        };
        writeln!(out, "  {why} from {from} for {days} days")?;
    }
    if let Some(next) = &result.next_slot {
        writeln!(out, "  next: {}", minute(next))?;
    }
    writeln!(out, "  {}", result.url)?;
    Ok(())
}

pub(crate) fn earliest(result: &Earliest, out: &mut impl Write) -> anyhow::Result<()> {
    let speciality = clean(&result.speciality.name);
    let place = clean(&result.place.name);
    let (checked, total) = (result.checked, result.total);
    let who = match result.within {
        Some(days) => format!("{total} with an appointment within {days} days"),
        None => total.to_string(),
    };
    writeln!(out, "{speciality}, {place}: checked {checked} of {who}")?;
    if let Some(gender) = result.gender {
        writeln!(out, "only {}, out of these", gender.name())?;
    }
    if let Some(insurance) = result.insurance {
        let (count, name) = (result.not_insured, insurance.name());
        writeln!(out, "only for {name} insurance: {count} left out")?;
    }
    if !result.complete {
        let hint = "others can have earlier appointments, check more with --check";
        writeln!(out, "{hint}")?;
    }
    for found in &result.appointments {
        writeln!(out, "\n{}", minute(&found.time))?;
        practitioner(&found.practitioner, out)?;
    }
    if result.appointments.is_empty() {
        writeln!(out, "no free appointments")?;
    }
    Ok(())
}

pub(crate) fn appointments(result: &Appointments, out: &mut impl Write) -> anyhow::Result<()> {
    let lists = [
        ("confirmed", &result.confirmed),
        ("pending", &result.pending),
        ("past", &result.past),
    ];
    for (title, list) in lists.iter().filter(|(_, list)| !list.is_empty()) {
        writeln!(out, "{title}:")?;
        for found in *list {
            own(found, out)?;
        }
    }
    if lists.iter().all(|(_, list)| list.is_empty()) {
        writeln!(out, "no appointments")?;
    }
    if result.more {
        writeln!(out, "Doctolib has more appointments than these")?;
    }
    Ok(())
}

pub(crate) fn own(found: &OwnAppointment, out: &mut impl Write) -> anyhow::Result<()> {
    let canceled = if found.canceled { ", canceled" } else { "" };
    writeln!(out, "\n  {}{canceled}", minute(&found.start))?;
    let who = join(&[Some(&found.practitioner), found.speciality.as_deref()]);
    writeln!(out, "  {who}")?;
    for (label, value) in [
        ("substitute: ", &found.substitute),
        ("", &found.visit_reason),
        ("for ", &found.patient),
        ("number ", &found.id),
        ("", &found.url),
    ] {
        if let Some(value) = value {
            writeln!(out, "    {label}{}", clean(value))?;
        }
    }
    Ok(())
}

/// What would be booked.
pub(crate) fn plan(plan: &BookingPlan, out: &mut impl Write) -> anyhow::Result<()> {
    writeln!(out, "\n  {}", minute(&plan.start))?;
    writeln!(out, "  {}", clean(&plan.name))?;
    let new = if plan.new_patient {
        "new there"
    } else {
        "was there before"
    };
    let insurance = plan.insurance.map(doctolib_core::Insurance::name);
    for (label, value) in [
        ("", address(&plan.address)),
        ("", clean(&plan.visit_reason.name)),
        ("for ", join(&[Some(&plan.patient), Some(new)])),
        ("insurance ", insurance.unwrap_or_default().to_owned()),
        ("", price(plan.price).unwrap_or_default()),
    ] {
        if !value.is_empty() {
            writeln!(out, "    {label}{value}")?;
        }
    }
    for notice in &plan.notices {
        writeln!(out, "  notice: {}", clean(notice))?;
    }
    Ok(())
}

pub(crate) fn booked(result: &OwnAppointment, out: &mut impl Write) -> anyhow::Result<()> {
    writeln!(out, "booked:")?;
    own(result, out)
}

pub(crate) fn canceled(result: &Canceled, out: &mut impl Write) -> anyhow::Result<()> {
    let own = &result.canceled;
    let (when, who) = (minute(&own.start), clean(&own.practitioner));
    writeln!(out, "canceled {when}, {who}")?;
    Ok(())
}

pub(crate) fn signed_in(result: &SignedIn, out: &mut impl Write) -> anyhow::Result<()> {
    match result.until {
        Some(until) => writeln!(out, "signed in, at least until {until}")?,
        None => writeln!(out, "signed in")?,
    }
    Ok(())
}

pub(crate) fn signed_out(result: &SignedOut, out: &mut impl Write) -> anyhow::Result<()> {
    let text = if result.removed {
        "removed the sign-in from the keychain"
    } else {
        "nobody was signed in"
    };
    writeln!(out, "{text}")?;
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
        let insurances = Some(reason.insurances.join(", ")).filter(|list| !list.is_empty());
        let insurances = insurances.map(|list| format!("[{list}]"));
        let details = join(&[insurances.as_deref(), price(reason.price).as_deref()]);
        let (id, name) = (reason.id, clean(&reason.name));
        writeln!(out, "  {id}  {}", format!("{name} {details}").trim_end())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use doctolib_core::model::{
        Appointment, Area, Keyword, MatchedReason, Place, Practice, Profile, ReasonName,
        VisitReason,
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

    fn erika() -> SearchResult {
        SearchResult {
            name: "Dr. Erika Muster".into(),
            speciality: Some("Zahnärztin".into()),
            gender: Some(doctolib_core::Gender::Female),
            address: street(),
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

    fn town() -> Place {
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

    fn dentist() -> Keyword {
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
            results: vec![erika(), empty],
        };
        assert_eq!(
            printed(|out| search(&result, out)),
            "Zahnarzt, Musterstadt: 2 results, page 1\n\
             \nDr. Erika Muster, Zahnärztin\n  Musterweg 1, 12345 Musterstadt\n  \
             languages: de, en\n  \
             sector: contracted 1\n  \
             books: Kontrolle, 35 EUR, no new patients\n  \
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
    }

    #[test]
    fn prints_free_times() {
        let mut result = Slots {
            name: "Dr. Erika Muster".into(),
            visit_reason: ReasonName {
                id: 1,
                name: "Kontrolle".into(),
            },
            from: jiff::civil::date(2027, 1, 20),
            days: 7,
            slots: vec!["2027-01-21T13:30:00.000+01:00".into()],
            next_slot: None,
            not_yet_open: false,
            url: "https://www.doctolib.de/x".into(),
        };
        let print = |result: &Slots| {
            let text = printed(|out| slots(result, out));
            let start = "Dr. Erika Muster, Kontrolle\n  ";
            let text = text.strip_prefix(start).unwrap();
            let end = "\n  https://www.doctolib.de/x\n";
            text.strip_suffix(end).unwrap().to_owned()
        };
        assert_eq!(print(&result), "2027-01-21 13:30");
        result.slots.clear();
        result.next_slot = Some("2027-02-01T08:00:00.000+01:00".into());
        assert_eq!(
            print(&result),
            "nothing free from 2027-01-20 for 7 days\n  next: 2027-02-01 08:00"
        );
        result.next_slot = None;
        result.not_yet_open = true;
        assert_eq!(
            print(&result),
            "not open for booking yet from 2027-01-20 for 7 days"
        );
    }

    #[test]
    fn prints_the_earliest_appointments() {
        let mut result = Earliest {
            speciality: dentist(),
            place: town(),
            checked: 10,
            total: 20,
            within: None,
            gender: None,
            insurance: None,
            not_insured: 0,
            complete: false,
            appointments: vec![Appointment {
                time: "2027-01-21T13:30:00.000+01:00".into(),
                practitioner: erika(),
            }],
        };
        let text = printed(|out| earliest(&result, out));
        let start = "Zahnarzt, Musterstadt: checked 10 of 20\nothers can have earlier \
                     appointments, check more with --check\n\n2027-01-21 13:30\nDr. Erika Muster";
        assert!(text.starts_with(start), "{text}");
        result.appointments.clear();
        let text = printed(|out| earliest(&result, out));
        assert!(text.ends_with("--check\nno free appointments\n"), "{text}");
        result.complete = true;
        result.within = Some(3);
        result.gender = Some(doctolib_core::Gender::Male);
        result.insurance = Some(doctolib_core::Insurance::Public);
        result.not_insured = 2;
        let text = printed(|out| earliest(&result, out));
        let expected = "checked 10 of 20 with an appointment within 3 days\n\
                        only male, out of these\n\
                        only for public insurance: 2 left out\nno free appointments\n";
        assert!(text.ends_with(expected), "{text}");
    }

    #[test]
    fn prints_what_would_be_booked() {
        let mut appointment = BookingPlan {
            start: "2027-01-21T13:30:00.000+01:00".into(),
            name: "Dr. Erika Muster".into(),
            address: street(),
            visit_reason: ReasonName {
                id: 1,
                name: "Kontrolle".into(),
            },
            patient: "Mia Muster".into(),
            new_patient: true,
            insurance: Some(doctolib_core::Insurance::Public),
            price: None,
            notices: vec!["Bitte\u{1b} nüchtern kommen".into()],
            url: "https://www.doctolib.de/x".into(),
        };
        let text = printed(|out| plan(&appointment, out));
        assert!(text.starts_with("\n  2027-01-21 13:30\n  Dr. Erika Muster\n"));
        let end = "    Kontrolle\n    for Mia Muster, new there\n    insurance public\n  \
                   notice: Bitte nüchtern kommen\n";
        assert!(text.ends_with(end), "{text}");
        appointment.new_patient = false;
        appointment.insurance = None;
        appointment.notices.clear();
        let text = printed(|out| plan(&appointment, out));
        assert!(
            text.ends_with("for Mia Muster, was there before\n"),
            "{text}"
        );
    }

    #[test]
    fn prints_prices() {
        let shown = |from, to| price(Some(Price { from, to }));
        assert_eq!(shown(35.0, None).as_deref(), Some("from 35 EUR"));
        assert_eq!(price(None), None);
    }

    #[test]
    fn prints_profiles() {
        let result = ProfileDetails {
            id: Some(9),
            name: "Dr. Erika Muster".into(),
            speciality: Some("Zahnärztin".into()),
            url: "https://www.doctolib.de/x".into(),
            practices: vec![Practice {
                ids: vec![3],
                name: Some("Praxis Muster".into()),
                address: street(),
                phone: None,
            }],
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
                },
                VisitReason {
                    id: 4,
                    name: "Beratung".into(),
                    insurances: Vec::new(),
                    price: None,
                    agenda_ids: vec![2],
                    practice_ids: vec![3],
                },
            ],
        };
        assert_eq!(
            printed(|out| profile(&result, out)),
            "Dr. Erika Muster, Zahnärztin\n  https://www.doctolib.de/x\n  \
             Praxis Muster, Musterweg 1, 12345 Musterstadt\n\
             \nbookable online:\n  1  Kontrolle [private, public], 35 to 50.5 EUR\n  4  Beratung\n"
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
            canceled: true,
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
            "confirmed:\n\n  2027-01-21 13:30, canceled\n  Dr. Erika Muster, Zahnärztin\n    \
             substitute: Dr. Max Beispiel\n    Kontrolle\n    for Mia Muster\n    \
             https://www.doctolib.de/x\nDoctolib has more appointments than these\n"
        );
        result.confirmed.clear();
        result.more = false;
        let text = printed(|out| appointments(&result, out));
        assert_eq!(text, "no appointments\n");
    }

    #[test]
    fn prints_the_sign_in() {
        let until = |until| printed(|out| signed_in(&SignedIn { until }, out));
        assert_eq!(until(None), "signed in\n");
        let end = "2027-01-29T00:00:00Z".parse().unwrap();
        let expected = "signed in, at least until 2027-01-29T00:00:00Z\n";
        assert_eq!(until(Some(end)), expected);
        let out = |removed| printed(|out| signed_out(&SignedOut { removed }, out));
        assert_eq!(out(true), "removed the sign-in from the keychain\n");
        assert_eq!(out(false), "nobody was signed in\n");
    }
}
