//! Text output of `book`, `cancel`, `appointments` and `people`.

use std::io::Write;

use doctolib_core::age::counted;
use doctolib_core::model::{Appointments, BookingPlan, OwnAppointment, People};

use super::{address, clean, join, minute, price};
use crate::booking::Canceled;

pub(crate) fn appointments(result: &Appointments, out: &mut impl Write) -> anyhow::Result<()> {
    let lists = [
        ("Confirmed", &result.confirmed),
        ("Pending", &result.pending),
        ("Past", &result.past),
    ];
    for (title, list) in lists.iter().filter(|(_, list)| !list.is_empty()) {
        writeln!(out, "{title}:")?;
        for found in *list {
            own(found, out)?;
        }
    }
    if lists.iter().all(|(_, list)| list.is_empty()) {
        writeln!(out, "No appointments.")?;
    }
    if result.has_more {
        writeln!(out, "\nYou have more upcoming appointments on the website.")?;
    }
    Ok(())
}

pub(crate) fn own(found: &OwnAppointment, out: &mut impl Write) -> anyhow::Result<()> {
    let canceled = if found.canceled { ", canceled" } else { "" };
    writeln!(out, "\n  {}{canceled}", minute(&found.start))?;
    let who = join(&[Some(&found.practitioner), found.specialty.as_deref()]);
    writeln!(out, "  {who}")?;
    for (label, value) in [
        ("substitute: ", &found.substitute),
        ("", &found.appointment_type),
        ("for ", &found.patient),
        ("", &found.address.as_ref().map(address)),
        ("", &found.url),
    ] {
        if let Some(value) = value.as_ref().filter(|value| !value.is_empty()) {
            writeln!(out, "    {label}{}", clean(value))?;
        }
    }
    Ok(())
}

pub(crate) fn people(result: &People, out: &mut impl Write) -> anyhow::Result<()> {
    for person in &result.people {
        let you = if person.account_holder { " (you)" } else { "" };
        let age = person.age.map(|age| counted(age, "year"));
        let insurance = person.insurance.map(doctolib_core::Insurance::name);
        let name = format!("{}{you}", person.name);
        writeln!(out, "{}", join(&[Some(&name), age.as_deref(), insurance]))?;
    }
    Ok(())
}

/// Prints what would be booked.
pub(crate) fn plan(plan: &BookingPlan, out: &mut impl Write) -> anyhow::Result<()> {
    writeln!(out, "\n  {}", minute(&plan.start))?;
    writeln!(out, "  {}", clean(&plan.name))?;
    let new = if plan.new_patient {
        "new patient"
    } else {
        "existing patient"
    };
    let insurance = plan.insurance.map(doctolib_core::Insurance::name);
    for (label, value) in [
        ("", address(&plan.address)),
        ("", clean(&plan.appointment_type.name)),
        ("for ", join(&[Some(&plan.patient), Some(new)])),
        (
            "address: ",
            plan.patient_address.as_ref().map_or_default(address),
        ),
        (
            "substitute: ",
            plan.substitute.as_deref().map_or_default(clean),
        ),
        ("insurance: ", insurance.unwrap_or_default().to_owned()),
        ("", price(plan.price).unwrap_or_default()),
    ] {
        if !value.is_empty() {
            writeln!(out, "    {label}{value}")?;
        }
    }
    for notice in &plan.notices {
        writeln!(out, "  note: {}", clean(notice))?;
    }
    Ok(())
}

pub(crate) fn booked(result: &OwnAppointment, out: &mut impl Write) -> anyhow::Result<()> {
    let open = " (still to be confirmed by the practice)";
    writeln!(out, "Booked{}:", if result.pending { open } else { "" })?;
    own(result, out)
}

pub(crate) fn canceled(result: &Canceled, out: &mut impl Write) -> anyhow::Result<()> {
    let own = &result.canceled;
    let (when, who) = (minute(&own.start), clean(&own.practitioner));
    writeln!(out, "Canceled: {when}, {who}")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use doctolib_core::model::{Address, TypeName};

    use super::*;

    fn printed(print: impl FnOnce(&mut Vec<u8>) -> anyhow::Result<()>) -> String {
        let mut out = Vec::new();
        print(&mut out).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn prints_what_would_be_booked() {
        let mut appointment = BookingPlan {
            start: "2027-01-21T13:30:00.000+01:00".into(),
            name: "Dr. Erika Muster".into(),
            address: Address::default(),
            appointment_type: TypeName {
                id: 1,
                name: "Kontrolle".into(),
            },
            patient: "Mia Muster".into(),
            patient_address: Address::parse("Musterweg 1, 12345 Musterstadt"),
            new_patient: true,
            insurance: Some(doctolib_core::Insurance::Public),
            price: None,
            substitute: Some("Dr. Max Beispiel".into()),
            notices: vec!["Bitte\u{1b} nüchtern kommen".into()],
            url: "https://www.doctolib.de/x".into(),
        };
        let text = printed(|out| plan(&appointment, out));
        assert!(text.starts_with("\n  2027-01-21 13:30\n  Dr. Erika Muster\n"));
        let end = "    Kontrolle\n    for Mia Muster, new patient\n    address: Musterweg 1, 12345 Musterstadt\n    substitute: Dr. Max Beispiel\n    insurance: public\n  \
                   note: Bitte nüchtern kommen\n";
        assert!(text.ends_with(end), "{text}");
        appointment.new_patient = false;
        appointment.patient_address = None;
        appointment.insurance = None;
        appointment.substitute = None;
        appointment.notices.clear();
        let text = printed(|out| plan(&appointment, out));
        assert!(
            text.ends_with("for Mia Muster, existing patient\n"),
            "{text}"
        );
    }
}
