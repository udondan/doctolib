//! Text output of `book`, `cancel`, `appointments` and `people`.

use std::io::Write;

use doctolib_core::model::{Appointments, BookingPlan, OwnAppointment, People};
use doctolib_core::{Insurance, age, tr};

use super::slots::on_request;
use super::{address, clean, join, label, minute, price};
use crate::booking::Canceled;

pub(crate) fn appointments(result: &Appointments, out: &mut impl Write) -> anyhow::Result<()> {
    let lists = [
        (
            tr!(
                en: "Confirmed",
                de: "Bestätigt",
                fr: "Confirmés",
                it: "Confermati",
            ),
            &result.confirmed,
        ),
        (
            tr!(
                en: "Pending",
                de: "Noch nicht bestätigt",
                fr: "En attente",
                it: "In attesa",
            ),
            &result.pending,
        ),
        (
            tr!(
                en: "Past",
                de: "Vergangen",
                fr: "Passés",
                it: "Passati",
            ),
            &result.past,
        ),
    ];
    for (title, list) in lists.iter().filter(|(_, list)| !list.is_empty()) {
        writeln!(out, "{}", label(title).trim_end())?;
        for found in *list {
            own(found, out)?;
        }
    }
    if lists.iter().all(|(_, list)| list.is_empty()) {
        let none = tr!(
            en: "No appointments.",
            de: "Keine Termine.",
            fr: "Aucun rendez-vous.",
            it: "Nessun appuntamento.",
        );
        writeln!(out, "{none}")?;
    }
    if result.has_more {
        writeln!(out, "\n{}", more_on_website())?;
    }
    Ok(())
}

/// Tells the user that the list is incomplete.
pub(crate) fn more_on_website() -> String {
    tr!(
        en: "You have more upcoming appointments on the website.",
        de: "Auf der Website finden Sie weitere bevorstehende Termine.",
        fr: "Vous avez d'autres rendez-vous à venir sur le site.",
        it: "Sul sito trovi altri appuntamenti in programma.",
    )
}

/// Label for the person standing in for a practitioner.
pub(super) fn substitute() -> String {
    label(&tr!(
        en: "substitute",
        de: "Vertretung",
        fr: "remplaçant",
        it: "sostituto",
    ))
}

/// Label for the patient.
pub(super) fn for_whom() -> String {
    tr!(en: "for ", de: "für ", fr: "pour ", it: "per ")
}

pub(crate) fn own(found: &OwnAppointment, out: &mut impl Write) -> anyhow::Result<()> {
    let canceled = if found.canceled {
        tr!(
            en: ", canceled",
            de: ", abgesagt",
            fr: ", annulé",
            it: ", disdetto",
        )
    } else {
        String::new()
    };
    writeln!(out, "\n  {}{canceled}", minute(&found.start))?;
    let who = join(&[Some(&found.practitioner), found.specialty.as_deref()]);
    writeln!(out, "  {who}")?;
    for (label, value) in [
        (substitute(), &found.substitute),
        (String::new(), &found.appointment_type),
        (for_whom(), &found.patient),
        (String::new(), &found.address.as_ref().map(address)),
        (String::new(), &found.url),
    ] {
        if let Some(value) = value.as_ref().filter(|value| !value.is_empty()) {
            writeln!(out, "    {label}{}", clean(value))?;
        }
    }
    Ok(())
}

pub(crate) fn people(result: &People, out: &mut impl Write) -> anyhow::Result<()> {
    for person in &result.people {
        let you = if person.account_holder {
            tr!(
                en: " (you)",
                de: " (Sie)",
                fr: " (vous)",
                it: " (tu)",
            )
        } else {
            String::new()
        };
        let age = person.age.map(age::years);
        let insurance = person.insurance.map(Insurance::label);
        let name = format!("{}{you}", person.name);
        let details = join(&[Some(&name), age.as_deref(), insurance.as_deref()]);
        writeln!(out, "{details}")?;
    }
    Ok(())
}

/// Prints what would be booked.
pub(crate) fn plan(plan: &BookingPlan, out: &mut impl Write) -> anyhow::Result<()> {
    writeln!(out, "\n  {}", minute(&plan.start))?;
    writeln!(out, "  {}", clean(&plan.name))?;
    let new = if plan.new_patient {
        tr!(
            en: "new patient",
            de: "neu in der Praxis",
            fr: "nouveau patient",
            it: "nuovo paziente",
        )
    } else {
        tr!(
            en: "existing patient",
            de: "schon einmal in der Praxis gewesen",
            fr: "déjà patient du cabinet",
            it: "già paziente dello studio",
        )
    };
    let insurance = plan.insurance.map(Insurance::label);
    for (label, value) in [
        (String::new(), address(&plan.address)),
        (String::new(), clean(&plan.appointment_type.name)),
        (for_whom(), join(&[Some(&plan.patient), Some(&new)])),
        (
            label(&tr!(en: "address", de: "Adresse", fr: "adresse", it: "indirizzo")),
            plan.patient_address.as_ref().map_or_default(address),
        ),
        (
            substitute(),
            plan.substitute.as_deref().map_or_default(clean),
        ),
        (
            label(&tr!(
                en: "insurance",
                de: "Versicherung",
                fr: "assurance",
                it: "assicurazione",
            )),
            insurance.unwrap_or_default(),
        ),
        (String::new(), price(plan.price).unwrap_or_default()),
        (
            String::new(),
            plan.on_request.then(on_request).unwrap_or_default(),
        ),
    ] {
        if !value.is_empty() {
            writeln!(out, "    {label}{value}")?;
        }
    }
    let hint = label(&tr!(
        en: "note",
        de: "Hinweis",
        fr: "remarque",
        it: "nota",
    ));
    for notice in &plan.notices {
        writeln!(out, "  {hint}{}", clean(notice))?;
    }
    Ok(())
}

pub(crate) fn booked(result: &OwnAppointment, out: &mut impl Write) -> anyhow::Result<()> {
    let title = if result.pending {
        tr!(
            en: "Requested (still to be confirmed by the practice):",
            de: "Angefragt (die Praxis muss noch zustimmen):",
            fr: "Demande envoyée (à confirmer par le cabinet) :",
            it: "Richiesta inviata (in attesa di conferma dello studio):",
        )
    } else {
        tr!(en: "Booked:", de: "Gebucht:", fr: "Rendez-vous pris :", it: "Prenotato:")
    };
    writeln!(out, "{title}")?;
    own(result, out)
}

pub(crate) fn canceled(result: &Canceled, out: &mut impl Write) -> anyhow::Result<()> {
    let own = &result.canceled;
    let (when, who) = (minute(&own.start), clean(&own.practitioner));
    let done = label(&tr!(
        en: "Canceled",
        de: "Abgesagt",
        fr: "Annulé",
        it: "Disdetto",
    ));
    writeln!(out, "{done}{when}, {who}")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use doctolib_core::Lang;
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
            on_request: false,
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
        appointment.on_request = true;
        let text = printed(|out| plan(&appointment, out));
        let end =
            "for Mia Muster, existing patient\n    on request, to be confirmed by the practice\n";
        assert!(text.ends_with(end), "{text}");
    }

    #[test]
    fn prints_the_plan_in_all_languages() {
        let appointment = BookingPlan {
            start: "2027-01-21T13:30:00.000+01:00".into(),
            name: "Dr. Erika Muster".into(),
            address: Address::default(),
            appointment_type: TypeName {
                id: 1,
                name: "Kontrolle".into(),
            },
            patient: "Mia Muster".into(),
            patient_address: None,
            new_patient: true,
            insurance: Some(Insurance::Public),
            price: None,
            on_request: false,
            substitute: Some("Dr. Max Beispiel".into()),
            notices: vec!["Bitte nüchtern kommen".into()],
            url: "https://www.doctolib.de/x".into(),
        };
        for (lang, expected) in [
            (
                Lang::De,
                "\n  21.01.2027 13:30\n  Dr. Erika Muster\n    Kontrolle\n    \
                 für Mia Muster, neu in der Praxis\n    Vertretung: Dr. Max Beispiel\n    \
                 Versicherung: gesetzlich\n  Hinweis: Bitte nüchtern kommen\n",
            ),
            (
                Lang::Fr,
                "\n  21/01/2027 13:30\n  Dr. Erika Muster\n    Kontrolle\n    \
                 pour Mia Muster, nouveau patient\n    remplaçant : Dr. Max Beispiel\n    \
                 assurance : publique\n  remarque : Bitte nüchtern kommen\n",
            ),
            (
                Lang::It,
                "\n  21/01/2027 13:30\n  Dr. Erika Muster\n    Kontrolle\n    \
                 per Mia Muster, nuovo paziente\n    sostituto: Dr. Max Beispiel\n    \
                 assicurazione: pubblica\n  nota: Bitte nüchtern kommen\n",
            ),
        ] {
            let text = lang.within(|| printed(|out| plan(&appointment, out)));
            assert_eq!(text, expected);
        }
    }

    #[test]
    fn prints_people_in_all_languages() {
        let person = |name: &str, account_holder, age| doctolib_core::model::Person {
            name: name.to_owned(),
            account_holder,
            insurance: Some(Insurance::Private),
            age: Some(age),
        };
        let all = People {
            people: vec![
                person("Erika Muster", true, 40),
                person("Mia Muster", false, 1),
            ],
        };
        for (lang, expected) in [
            (
                Lang::En,
                "Erika Muster (you), 40 years, private\nMia Muster, 1 year, private\n",
            ),
            (
                Lang::De,
                "Erika Muster (Sie), 40 Jahre, privat\nMia Muster, 1 Jahr, privat\n",
            ),
            (
                Lang::Fr,
                "Erika Muster (vous), 40 ans, privée\nMia Muster, 1 an, privée\n",
            ),
            (
                Lang::It,
                "Erika Muster (tu), 40 anni, privata\nMia Muster, 1 anno, privata\n",
            ),
        ] {
            assert_eq!(lang.within(|| printed(|out| people(&all, out))), expected);
        }
    }
}
