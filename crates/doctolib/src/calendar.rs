//! Exports appointments as an iCalendar file (RFC 5545).

use std::io::Write;

use anyhow::Context as _;
use doctolib_core::model::{Address, OwnAppointment};
use doctolib_core::{Lang, tr};
use jiff::Timestamp;

/// Duration used if Doctolib doesn't provide an end time.
const USUAL: &str = "PT30M";
/// Maximum line length in bytes.
const LINE: usize = 75;

/// Writes the appointments. `times_only` leaves out all details, for calendars
/// that other people can see.
pub(crate) fn write(
    entries: &[&OwnAppointment],
    times_only: bool,
    now: Timestamp,
    out: &mut impl Write,
) -> anyhow::Result<()> {
    let product = format!(
        "-//doctolib//{}//{}",
        env!("CARGO_PKG_VERSION"),
        Lang::current().code().to_uppercase()
    );
    line("BEGIN", "VCALENDAR", out)?;
    line("VERSION", "2.0", out)?;
    line("PRODID", &product, out)?;
    for own in entries {
        event(own, times_only, now, out)?;
    }
    line("END", "VCALENDAR", out)
}

fn event(
    own: &OwnAppointment,
    times_only: bool,
    now: Timestamp,
    out: &mut impl Write,
) -> anyhow::Result<()> {
    let start: Timestamp = own.start.parse().context(tr!(
        en: "the start time is invalid",
        de: "Die Anfangszeit ist ungültig",
        fr: "l'heure de début n'est pas valide",
        it: "l'ora di inizio non è valida",
    ))?;
    let end = own.end.as_ref().and_then(|end| end.parse().ok());
    // Keep the ID stable, so that calendars update the existing entry.
    let id = own.id.clone().unwrap_or_else(|| utc(start));
    let status = match (own.canceled, own.pending) {
        (true, _) => "CANCELLED",
        (_, true) => "TENTATIVE",
        _ => "CONFIRMED",
    };
    line("BEGIN", "VEVENT", out)?;
    line("UID", &format!("{}@doctolib", escaped(&id)), out)?;
    line("DTSTAMP", &utc(now), out)?;
    line("DTSTART", &utc(start), out)?;
    match end.filter(|end| *end > start) {
        Some(end) => line("DTEND", &utc(end), out)?,
        None => line("DURATION", USUAL, out)?,
    }
    line("STATUS", status, out)?;
    if times_only {
        let title = tr!(
            en: "Appointment",
            de: "Termin",
            fr: "Rendez-vous",
            it: "Appuntamento",
        );
        line("SUMMARY", &title, out)?;
        return line("END", "VEVENT", out);
    }
    let title = match &own.patient {
        Some(patient) => format!("{} ({patient})", own.practitioner),
        None => own.practitioner.clone(),
    };
    line("SUMMARY", &escaped(&title), out)?;
    let place = own.address.as_ref().map_or_else(String::new, address);
    let substitute = own.substitute.as_ref();
    let substitute = substitute.map(|name| {
        tr!(
            en: "Substitute: {name}",
            de: "Vertretung: {name}",
            fr: "Remplaçant : {name}",
            it: "Sostituto: {name}",
        )
    });
    let details = [&own.specialty, &own.appointment_type, &substitute, &own.url];
    let details: Vec<&str> = details.into_iter().flatten().map(|text| &**text).collect();
    for (name, text) in [("LOCATION", place), ("DESCRIPTION", details.join("\n"))] {
        if !text.is_empty() {
            line(name, &escaped(&text), out)?;
        }
    }
    line("END", "VEVENT", out)
}

fn address(address: &Address) -> String {
    let town = [address.zipcode.as_deref(), address.city.as_deref()];
    let town = town.into_iter().flatten().collect::<Vec<_>>().join(" ");
    let parts = [address.street.as_deref(), Some(&*town)];
    let parts = parts.into_iter().flatten().filter(|part| !part.is_empty());
    parts.collect::<Vec<_>>().join(", ")
}

fn utc(time: Timestamp) -> String {
    time.strftime("%Y%m%dT%H%M%SZ").to_string()
}

/// Escapes characters that have a special meaning in iCalendar.
fn escaped(text: &str) -> String {
    let mut escaped = String::new();
    for c in text.chars() {
        match c {
            '\\' | ',' | ';' => escaped.extend(['\\', c]),
            '\n' => escaped.push_str("\\n"),
            c if c.is_control() => {}
            c => escaped.push(c),
        }
    }
    escaped
}

/// Writes a line, folding it if it's too long.
fn line(name: &str, value: &str, out: &mut impl Write) -> anyhow::Result<()> {
    let mut length = 0;
    for c in format!("{name}:{value}").chars() {
        if length + c.len_utf8() > LINE {
            write!(out, "\r\n ")?;
            length = 1;
        }
        write!(out, "{c}")?;
        length += c.len_utf8();
    }
    Ok(write!(out, "\r\n")?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own() -> OwnAppointment {
        OwnAppointment {
            id: Some("abc-7".into()),
            start: "2027-01-21T13:30:00.000+01:00".into(),
            end: Some("2027-01-21T13:45:00.000+01:00".into()),
            practitioner: "Dr. Erika Muster".into(),
            specialty: Some("Zahnärztin".into()),
            substitute: Some("Dr. Max Beispiel".into()),
            appointment_type: Some("Kontrolle; jährlich".into()),
            patient: Some("Mia Muster".into()),
            address: Some(Address {
                street: Some("Musterweg 1".into()),
                zipcode: Some("12345".into()),
                city: Some("Musterstadt".into()),
            }),
            canceled: false,
            pending: false,
            url: Some("https://www.doctolib.de/x".into()),
        }
    }

    fn written(entries: &[&OwnAppointment], times_only: bool) -> String {
        let now = "2027-01-01T08:00:00Z".parse().unwrap();
        let mut out = Vec::new();
        write(entries, times_only, now, &mut out).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn writes_a_calendar() {
        let text = written(&[&own()], false);
        assert!(text.lines().all(|line| line.len() <= LINE), "{text}");
        assert_eq!(text.matches("\r\n").count(), text.lines().count());
        let text = text.replace("\r\n ", "");
        let expected = [
            "BEGIN:VEVENT",
            "UID:abc-7@doctolib",
            "DTSTAMP:20270101T080000Z",
            "DTSTART:20270121T123000Z",
            "DTEND:20270121T124500Z",
            "STATUS:CONFIRMED",
            "SUMMARY:Dr. Erika Muster (Mia Muster)",
            "LOCATION:Musterweg 1\\, 12345 Musterstadt",
            "DESCRIPTION:Zahnärztin\\nKontrolle\\; jährlich\\nSubstitute: Dr. Max \
             Beispiel\\nhttps://www.doctolib.de/x",
            "END:VEVENT",
            "END:VCALENDAR",
        ];
        let lines: Vec<&str> = text.lines().skip(3).collect();
        assert_eq!(lines, expected);
    }

    #[test]
    fn hides_everything_except_the_time() {
        let mut own = own();
        (own.id, own.end, own.canceled) = (None, None, true);
        let text = written(&[&own], true);
        for hidden in ["Muster", "Zahn", "doctolib.de"] {
            assert!(!text.contains(hidden), "{text}");
        }
        for line in [
            "UID:20270121T123000Z@doctolib",
            "DURATION:PT30M",
            "STATUS:CANCELLED",
            "SUMMARY:Appointment",
        ] {
            assert!(text.contains(&format!("{line}\r\n")), "{text}");
        }
        (own.canceled, own.pending) = (false, true);
        (own.address, own.url) = (Some(Address::default()), None);
        let text = written(&[&own], false);
        assert!(text.contains("STATUS:TENTATIVE") && !text.contains("LOCATION"));
        own.start = "soon".into();
        let mut out = Vec::new();
        let written = write(&[&own], false, Timestamp::UNIX_EPOCH, &mut out);
        assert!(written.is_err());
    }

    #[test]
    fn writes_its_own_texts_in_the_users_language() {
        for (lang, title, label) in [
            (Lang::De, "Termin", "Vertretung: "),
            (Lang::Fr, "Rendez-vous", "Remplaçant : "),
            (Lang::It, "Appuntamento", "Sostituto: "),
        ] {
            let text = lang.within(|| written(&[&own()], true));
            assert!(text.contains(&format!("SUMMARY:{title}\r\n")), "{text}");
            let code = lang.code().to_uppercase();
            assert!(text.contains(&format!("//{code}\r\n")), "{text}");
            let text = lang.within(|| written(&[&own()], false));
            let text = text.replace("\r\n ", "");
            assert!(text.contains(&format!("{label}Dr. Max Beispiel")), "{text}");
        }
    }
}
