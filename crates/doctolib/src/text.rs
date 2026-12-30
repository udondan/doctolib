//! The results as text for a terminal.

mod booking;
mod watch;

use std::io::Write;

use crate::account::SignedOut;
use crate::blocklist::{Blocklist, Entry};
use doctolib_core::model::{
    Address, Earliest, ErrorBody, Keywords, Price, ProfileDetails, Search, SearchResult, SignedIn,
    Slots, VisitReason,
};
use doctolib_core::{Hours, Insurance};
use jiff::civil::Time;

pub(crate) use booking::{appointments, booked, canceled, own, plan};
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

/// The hours in words, like `after 17:00 on mon, fri`.
fn when(hours: &Hours) -> String {
    let time = |word: &str, time: Option<Time>| {
        time.map(|time| format!("{word} {}", time.strftime("%H:%M")))
    };
    let days: Vec<&str> = hours.weekdays.iter().map(|day| day.name()).collect();
    let days = (!days.is_empty()).then(|| format!("on {}", days.join(", ")));
    let parts = [
        time("from", hours.after),
        time("before", hours.before),
        days,
    ];
    parts.into_iter().flatten().collect::<Vec<_>>().join(" ")
}

pub(crate) fn slots(result: &Slots, out: &mut impl Write) -> anyhow::Result<()> {
    let (name, reason) = (&result.name, &result.visit_reason.name);
    writeln!(out, "{}", join(&[Some(name), Some(reason)]))?;
    if let Some(hours) = &result.hours {
        writeln!(out, "  only {}", when(hours))?;
    }
    for time in &result.slots {
        writeln!(out, "  {}", minute(time))?;
    }
    if result.slots.is_empty() {
        let (from, days) = (result.from, result.days);
        let why = if result.not_yet_open {
            "booking not open yet"
        } else {
            "no free appointments"
        };
        writeln!(out, "  {why} in the {days} days from {from}")?;
    }
    if let Some(next) = &result.next_slot {
        writeln!(out, "  next free appointment: {}", minute(next))?;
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
        writeln!(out, "Showing {} practitioners only.", gender.name())?;
    }
    if let Some(radius) = result.radius {
        writeln!(out, "Within {radius} km of the place only.")?;
    }
    let who = [
        result.new_patient.then(|| "new patients".to_owned()),
        result
            .insurance
            .map(|insurance| format!("{} insurance", insurance.name())),
    ];
    let who: Vec<String> = who.into_iter().flatten().collect();
    let only = [
        clean(&result.reasons.join(" or ")),
        Some(who.join(" with "))
            .filter(|who| !who.is_empty())
            .map_or(String::new(), |who| format!("for {who}")),
    ];
    let only = join(&only.each_ref().map(|part| Some(&**part)));
    if !only.is_empty() {
        writeln!(out, "Filter: {only} ({} without a match)", result.left_out)?;
    }
    hidden(result.blocked, out)?;
    if let (Some(hours), Some(until)) = (&result.hours, result.until) {
        writeln!(out, "Only appointments {}, until {until}.", when(hours))?;
    }
    if !result.complete {
        let hint = "Others may have earlier appointments. Use --check to check more.";
        writeln!(out, "{hint}")?;
    }
    for found in &result.appointments {
        writeln!(out, "\n{}", minute(&found.time))?;
        practitioner(&found.practitioner, out)?;
    }
    if result.appointments.is_empty() {
        writeln!(out, "No free appointments.")?;
    }
    Ok(())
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
            && reason.calendars(Some(*insurance), true).is_empty()
    };
    let all = [Insurance::Public, Insurance::Private];
    let names: Vec<_> = all.iter().filter(|i| closed(i)).map(|i| i.name()).collect();
    (!names.is_empty()).then(|| format!("no new patients ({})", names.join(", ")))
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
        let closed = closed_to_new(reason);
        let price = price(reason.price);
        let details = join(&[insurances.as_deref(), price.as_deref(), closed.as_deref()]);
        let (id, name) = (reason.id, clean(&reason.name));
        writeln!(out, "  {id}  {}", format!("{name} {details}").trim_end())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use doctolib_core::model::{
        Appointment, Appointments, Area, Closed, Keyword, MatchedReason, OwnAppointment, Place,
        Practice, Profile, ReasonName, VisitReason,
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

    fn erika() -> SearchResult {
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
            hours: None,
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
            "no free appointments in the 7 days from 2027-01-20\n  next free appointment: 2027-02-01 08:00"
        );
        result.next_slot = None;
        result.not_yet_open = true;
        assert_eq!(
            print(&result),
            "booking not open yet in the 7 days from 2027-01-20"
        );
    }

    #[test]
    fn says_when_the_user_has_time() {
        let result = Slots {
            name: "Praxis Muster".into(),
            visit_reason: ReasonName {
                id: 1,
                name: "Kontrolle".into(),
            },
            from: jiff::civil::date(2027, 1, 20),
            days: 7,
            slots: Vec::new(),
            hours: Some(Hours {
                after: Some(jiff::civil::time(17, 0, 0, 0)),
                ..Hours::default()
            }),
            next_slot: None,
            not_yet_open: false,
            url: "https://www.doctolib.de/x".into(),
        };
        let text = printed(|out| slots(&result, out));
        assert!(text.contains("Kontrolle\n  only from 17:00\n"), "{text}");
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
            radius: None,
            insurance: None,
            new_patient: false,
            reasons: Vec::new(),
            hours: None,
            until: None,
            reach: None,
            left_out: 0,
            blocked: 0,
            complete: false,
            appointments: vec![Appointment {
                time: "2027-01-21T13:30:00.000+01:00".into(),
                practitioner: erika(),
            }],
        };
        let text = printed(|out| earliest(&result, out));
        let start = "Zahnarzt, Musterstadt: checked 10 of 20\nOthers may have earlier \
                     appointments. Use --check to check more.\n\n2027-01-21 13:30\nDr. Erika Muster";
        assert!(text.starts_with(start), "{text}");
        result.appointments.clear();
        let text = printed(|out| earliest(&result, out));
        assert!(
            text.ends_with("check more.\nNo free appointments.\n"),
            "{text}"
        );
        result.complete = true;
        result.within = Some(3);
        result.gender = Some(doctolib_core::Gender::Male);
        result.insurance = Some(doctolib_core::Insurance::Public);
        result.new_patient = true;
        result.left_out = 2;
        result.blocked = 3;
        result.hours = Some(Hours {
            after: Some(jiff::civil::time(9, 0, 0, 0)),
            before: Some(jiff::civil::time(12, 0, 0, 0)),
            weekdays: vec![doctolib_core::Weekday::Mon, doctolib_core::Weekday::Fri],
        });
        result.until = Some(jiff::civil::date(2027, 3, 20));
        result.radius = Some(10);
        let text = printed(|out| earliest(&result, out));
        let expected = "checked 10 of 20 with an appointment within 3 days\n\
                        Showing male practitioners only.\n\
                        Within 10 km of the place only.\n\
                        Filter: for new patients with public insurance (2 without a match)\n\
                        Hidden by your blocklist: 3 (use --no-block to include)\n\
                        Only appointments from 09:00 before 12:00 on mon, fri, until 2027-03-20.\n\
                        No free appointments.\n";
        assert!(text.ends_with(expected), "{text}");
        result.insurance = None;
        result.new_patient = false;
        result.reasons = vec!["Sprechstunde".into()];
        let text = printed(|out| earliest(&result, out));
        let expected = "\nFilter: Sprechstunde (2 without a match)\n";
        assert!(text.contains(expected), "{text}");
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
                    closed: Vec::new(),
                    closed_to_new: vec![Closed {
                        insurance: Some("public".into()),
                        agenda_ids: vec![2],
                    }],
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
                },
            ],
        };
        assert_eq!(
            printed(|out| profile(&result, out)),
            "Dr. Erika Muster, Zahnärztin\n  https://www.doctolib.de/x\n  \
             Praxis Muster, Musterweg 1, 12345 Musterstadt\n\
             \nbookable online:\n  1  Kontrolle [private, public], 35 to 50.5 EUR, no new patients (public)\n  4  Beratung\n"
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
            "Confirmed:\n\n  2027-01-21 13:30, canceled\n  Dr. Erika Muster, Zahnärztin\n    \
             substitute: Dr. Max Beispiel\n    Kontrolle\n    for Mia Muster\n    \
             https://www.doctolib.de/x\n\nThere are more appointments on the website.\n"
        );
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
