//! What `book` and `cancel` print.

use std::io::Write;

use doctolib_core::model::{Appointments, BookingPlan, OwnAppointment};

use super::{address, clean, join, minute, price};
use crate::booking::Canceled;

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
        (
            "address ",
            plan.patient_address.as_ref().map_or_default(address),
        ),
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

#[cfg(test)]
mod tests {
    use doctolib_core::model::{Address, ReasonName};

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
            visit_reason: ReasonName {
                id: 1,
                name: "Kontrolle".into(),
            },
            patient: "Mia Muster".into(),
            patient_address: Address::parse("Musterweg 1, 12345 Musterstadt"),
            new_patient: true,
            insurance: Some(doctolib_core::Insurance::Public),
            price: None,
            notices: vec!["Bitte\u{1b} nüchtern kommen".into()],
            url: "https://www.doctolib.de/x".into(),
        };
        let text = printed(|out| plan(&appointment, out));
        assert!(text.starts_with("\n  2027-01-21 13:30\n  Dr. Erika Muster\n"));
        let end = "    Kontrolle\n    for Mia Muster, new there\n    address Musterweg 1, 12345 Musterstadt\n    insurance public\n  \
                   notice: Bitte nüchtern kommen\n";
        assert!(text.ends_with(end), "{text}");
        appointment.new_patient = false;
        appointment.patient_address = None;
        appointment.insurance = None;
        appointment.notices.clear();
        let text = printed(|out| plan(&appointment, out));
        assert!(
            text.ends_with("for Mia Muster, was there before\n"),
            "{text}"
        );
    }
}
