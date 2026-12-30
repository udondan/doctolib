//! What `slots` and `earliest` print.

use std::io::Write;

use doctolib_core::Hours;
use doctolib_core::model::{Earliest, Slots};
use jiff::civil::Time;

use super::{clean, hidden, join, minute, practitioner};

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
    let note = |time: &String, request: bool| {
        let mut others = result.substitutes.iter();
        let other = others.find(|other| other.slots.contains(time));
        let other = other.map(|other| format!("substitute: {}", clean(&other.name)));
        let request = request.then(|| "on request, the practice has to confirm it".to_owned());
        let notes: Vec<String> = [other, request].into_iter().flatten().collect();
        let notes = Some(notes.join("; ")).filter(|notes| !notes.is_empty());
        notes.map_or_else(String::new, |notes| format!("  ({notes})"))
    };
    for (times, request) in [(&result.slots, false), (&result.requests, true)] {
        for time in times {
            writeln!(out, "  {}{}", minute(time), note(time, request))?;
        }
    }
    if result.slots.is_empty() && result.requests.is_empty() {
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
        result.age.as_ref().map(|age| format!("age {age}")),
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
        if let Some(name) = &found.substitute {
            writeln!(out, "  substitute: {}", clean(name))?;
        }
        if found.request {
            writeln!(out, "  on request, the practice has to confirm it")?;
        }
        practitioner(&found.practitioner, out)?;
    }
    if result.appointments.is_empty() {
        writeln!(out, "No free appointments.")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use doctolib_core::model::{Appointment, ReasonName};

    use super::super::tests::{dentist, erika, printed, town};
    use super::*;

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
            substitutes: Vec::new(),
            requests: Vec::new(),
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
    fn marks_substitutes_and_requests() {
        let time = |hour: u32| format!("2027-01-21T{hour}:30:00.000+01:00");
        let result = Slots {
            name: "Praxis Muster".into(),
            visit_reason: ReasonName {
                id: 1,
                name: "Kontrolle".into(),
            },
            from: jiff::civil::date(2027, 1, 20),
            days: 7,
            slots: vec![time(13), time(14)],
            substitutes: vec![doctolib_core::model::Substitute {
                name: "Dr. Max Beispiel".into(),
                slots: vec![time(14), time(15)],
            }],
            requests: vec![time(15)],
            hours: None,
            next_slot: None,
            not_yet_open: false,
            url: "https://www.doctolib.de/x".into(),
        };
        let text = printed(|out| slots(&result, out));
        let expected = "  2027-01-21 13:30\n  2027-01-21 14:30  (substitute: Dr. Max Beispiel)\n  \
                        2027-01-21 15:30  (substitute: Dr. Max Beispiel; on request, the practice has to confirm it)\n";
        assert!(text.contains(expected), "{text}");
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
            substitutes: Vec::new(),
            requests: Vec::new(),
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
            age: None,
            reasons: Vec::new(),
            hours: None,
            until: None,
            reach: None,
            left_out: 0,
            blocked: 0,
            complete: false,
            appointments: vec![Appointment {
                time: "2027-01-21T13:30:00.000+01:00".into(),
                substitute: None,
                request: false,
                practitioner: erika(),
            }],
        };
        let text = printed(|out| earliest(&result, out));
        let start = "Zahnarzt, Musterstadt: checked 10 of 20\nOthers may have earlier \
                     appointments. Use --check to check more.\n\n2027-01-21 13:30\nDr. Erika Muster";
        assert!(text.starts_with(start), "{text}");
        result.appointments[0].substitute = Some("Dr. Max Beispiel".into());
        result.appointments[0].request = true;
        let text = printed(|out| earliest(&result, out));
        let expected = "13:30\n  substitute: Dr. Max Beispiel\n  on request, the practice";
        assert!(text.contains(expected), "{text}");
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
        result.age = Some("6 years".into());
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
                        Filter: for new patients with age 6 years with public insurance (2 without a match)\n\
                        Hidden by your blocklist: 3 (use --no-block to include)\n\
                        Only appointments from 09:00 before 12:00 on mon, fri, until 2027-03-20.\n\
                        No free appointments.\n";
        assert!(text.ends_with(expected), "{text}");
        result.insurance = None;
        result.new_patient = false;
        result.age = None;
        result.reasons = vec!["Sprechstunde".into()];
        let text = printed(|out| earliest(&result, out));
        let expected = "\nFilter: Sprechstunde (2 without a match)\n";
        assert!(text.contains(expected), "{text}");
    }
}
