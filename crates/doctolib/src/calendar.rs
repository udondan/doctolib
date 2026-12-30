//! Appointments as a calendar file (iCalendar, RFC 5545).

use std::io::Write;

use anyhow::Context as _;
use doctolib_core::model::{Address, OwnAppointment};
use jiff::Timestamp;

/// How long an appointment is in the calendar if Doctolib does not say.
const USUAL: &str = "PT30M";
/// The longest line in bytes.
const LINE: usize = 75;

/// An appointment, and whether the practice has confirmed it.
pub(crate) type Entry<'a> = (&'a OwnAppointment, bool);

/// Writes the appointments. With `discreet`, only when they are, for a calendar
/// that others can see.
pub(crate) fn write(
    entries: &[Entry<'_>],
    discreet: bool,
    now: Timestamp,
    out: &mut impl Write,
) -> anyhow::Result<()> {
    let product = concat!("-//doctolib//", env!("CARGO_PKG_VERSION"), "//EN");
    line("BEGIN", "VCALENDAR", out)?;
    line("VERSION", "2.0", out)?;
    line("PRODID", product, out)?;
    for (own, confirmed) in entries {
        event(own, *confirmed, discreet, now, out)?;
    }
    line("END", "VCALENDAR", out)
}

fn event(
    own: &OwnAppointment,
    confirmed: bool,
    discreet: bool,
    now: Timestamp,
    out: &mut impl Write,
) -> anyhow::Result<()> {
    let start: Timestamp = own.start.parse().context("the time is not readable")?;
    let end = own.end.as_ref().and_then(|end| end.parse().ok());
    // The same one each time, so that a calendar updates its entry.
    let id = own.id.clone().unwrap_or_else(|| utc(start));
    let status = match (own.canceled, confirmed) {
        (true, _) => "CANCELLED",
        (_, true) => "CONFIRMED",
        _ => "TENTATIVE",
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
    if discreet {
        line("SUMMARY", "Appointment", out)?;
        return line("END", "VEVENT", out);
    }
    let title = match &own.patient {
        Some(patient) => format!("{} ({patient})", own.practitioner),
        None => own.practitioner.clone(),
    };
    line("SUMMARY", &escaped(&title), out)?;
    let place = own.address.as_ref().map_or_else(String::new, address);
    let substitute = own.substitute.as_ref();
    let substitute = substitute.map(|name| format!("Substitute: {name}"));
    let details = [&own.speciality, &own.visit_reason, &substitute, &own.url];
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

/// A text without what would end it or the line.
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

/// A line, which goes on after a line break and a space if it is long.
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
            speciality: Some("Zahnärztin".into()),
            substitute: Some("Dr. Max Beispiel".into()),
            visit_reason: Some("Kontrolle; jährlich".into()),
            patient: Some("Mia Muster".into()),
            address: Some(Address {
                street: Some("Musterweg 1".into()),
                zipcode: Some("12345".into()),
                city: Some("Musterstadt".into()),
            }),
            canceled: false,
            url: Some("https://www.doctolib.de/x".into()),
        }
    }

    fn written(entries: &[Entry<'_>], discreet: bool) -> String {
        let now = "2027-01-01T08:00:00Z".parse().unwrap();
        let mut out = Vec::new();
        write(entries, discreet, now, &mut out).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn writes_a_calendar() {
        let text = written(&[(&own(), true)], false);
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
            "DESCRIPTION:Zahnärztin\\nKontrolle\\; jährlich\\nSubstitute: Dr. Max Beispiel\\nhttps://www.doctolib.de/x",
            "END:VEVENT",
            "END:VCALENDAR",
        ];
        let lines: Vec<&str> = text.lines().skip(3).collect();
        assert_eq!(lines, expected);
    }

    #[test]
    fn hides_all_but_the_time() {
        let mut own = own();
        (own.id, own.end, own.canceled) = (None, None, true);
        let text = written(&[(&own, true)], true);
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
        own.canceled = false;
        (own.address, own.url) = (Some(Address::default()), None);
        let text = written(&[(&own, false)], false);
        assert!(text.contains("STATUS:TENTATIVE") && !text.contains("LOCATION"));
        own.start = "soon".into();
        let mut out = Vec::new();
        let written = write(&[(&own, true)], false, Timestamp::UNIX_EPOCH, &mut out);
        assert!(written.is_err());
    }
}
