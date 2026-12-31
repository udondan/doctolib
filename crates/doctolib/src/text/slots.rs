//! Text output of `slots` and `earliest`.

use std::io::Write;

use doctolib_core::model::{Earliest, Slots};
use doctolib_core::{Age, Hours, day, tr};
use jiff::civil::Time;

use super::booking::substitute;
use super::{clean, hidden, join, label, minute, or, practitioner};

/// Describes the requested hours, e.g. `from 17:00 on mon, fri`.
fn when(hours: &Hours) -> String {
    let time = |time: Time| time.strftime("%H:%M").to_string();
    let times = match (hours.after.map(time), hours.before.map(time)) {
        (Some(after), Some(before)) => Some(tr!(
            en: "from {after} before {before}",
            de: "von {after} bis {before} Uhr",
            fr: "de {after} à {before}",
            it: "dalle {after} alle {before}",
        )),
        (Some(after), None) => Some(tr!(
            en: "from {after}",
            de: "ab {after} Uhr",
            fr: "à partir de {after}",
            it: "dalle {after}",
        )),
        (None, Some(before)) => Some(tr!(
            en: "before {before}",
            de: "vor {before} Uhr",
            fr: "avant {before}",
            it: "prima delle {before}",
        )),
        (None, None) => None,
    };
    let days: Vec<&str> = hours.weekdays.iter().map(|day| day.label()).collect();
    let days = days.join(", ");
    let days = (!days.is_empty()).then(|| {
        tr!(
            en: "on {days}",
            de: "am {days}",
            fr: "les {days}",
            it: "nei giorni {days}",
        )
    });
    let parts = [times, days];
    parts.into_iter().flatten().collect::<Vec<_>>().join(" ")
}

pub(super) fn on_request() -> String {
    tr!(
        en: "on request, to be confirmed by the practice",
        de: "auf Anfrage, die Praxis muss noch zustimmen",
        fr: "sur demande, à confirmer par le cabinet",
        it: "su richiesta, da confermare dallo studio",
    )
}

pub(crate) fn slots(result: &Slots, out: &mut impl Write) -> anyhow::Result<()> {
    let (name, kind) = (&result.name, &result.appointment_type.name);
    writeln!(out, "{}", join(&[Some(name), Some(kind)]))?;
    if let Some(hours) = &result.hours {
        let when = when(hours);
        let only = tr!(
            en: "only {when}",
            de: "nur {when}",
            fr: "uniquement {when}",
            it: "solo {when}",
        );
        writeln!(out, "  {only}")?;
    }
    let note = |time: &String, request: bool| {
        let mut others = result.substitutes.iter();
        let other = others.find(|other| other.slots.contains(time));
        let other = other.map(|other| format!("{}{}", substitute(), clean(&other.name)));
        let request = request.then(on_request);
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
        let (from, days) = (day(result.from), result.days);
        let why = if result.not_yet_open {
            tr!(
                en: "not open for booking yet in the {days} days from {from}",
                de: "noch nicht buchbar (Zeitraum: {days} Tage ab {from})",
                fr: "pas encore ouvert à la réservation (période : {days} jours à partir du {from})",
                it: "non ancora prenotabile (periodo: {days} giorni dal {from})",
            )
        } else {
            tr!(
                en: "nothing available in the {days} days from {from}",
                de: "nichts frei (Zeitraum: {days} Tage ab {from})",
                fr: "aucune disponibilité (période : {days} jours à partir du {from})",
                it: "nessuna disponibilità (periodo: {days} giorni dal {from})",
            )
        };
        writeln!(out, "  {why}")?;
    }
    if let Some(next) = &result.next_slot {
        let title = label(&tr!(
            en: "next available",
            de: "nächster freier Termin",
            fr: "prochaine disponibilité",
            it: "prossima disponibilità",
        ));
        writeln!(out, "  {title}{}", minute(next))?;
    }
    writeln!(out, "  {}", result.url)?;
    Ok(())
}

pub(crate) fn earliest(result: &Earliest, out: &mut impl Write) -> anyhow::Result<()> {
    let specialty = clean(&result.specialty.name);
    let location = clean(&result.location.name);
    let (checked, total) = (result.checked, result.total);
    let title = match result.within {
        Some(days) => tr!(
            en: "{specialty}, {location}: checked {checked} of {total} with availability in the next {days} days",
            de: "{specialty}, {location}: {checked} von {total} mit freien Terminen in den nächsten {days} Tagen geprüft",
            fr: "{specialty}, {location} : {checked} vérifiés sur {total} ayant des disponibilités dans les {days} prochains jours",
            it: "{specialty}, {location}: {checked} controllati su {total} con disponibilità nei prossimi {days} giorni",
        ),
        None => tr!(
            en: "{specialty}, {location}: checked {checked} of {total}",
            de: "{specialty}, {location}: {checked} von {total} geprüft",
            fr: "{specialty}, {location} : {checked} vérifiés sur {total}",
            it: "{specialty}, {location}: {checked} controllati su {total}",
        ),
    };
    writeln!(out, "{title}")?;
    filters(result, out)?;
    for found in &result.appointments {
        writeln!(out, "\n{}", minute(&found.time))?;
        if let Some(name) = &found.substitute {
            writeln!(out, "  {}{}", substitute(), clean(name))?;
        }
        if found.on_request {
            writeln!(out, "  {}", on_request())?;
        }
        practitioner(&found.practitioner, out)?;
    }
    if result.appointments.is_empty() {
        let none = tr!(
            en: "No appointments available.",
            de: "Keine freien Termine.",
            fr: "Aucun rendez-vous disponible.",
            it: "Nessun appuntamento disponibile.",
        );
        writeln!(out, "{none}")?;
    }
    Ok(())
}

/// Describes what the results are limited to.
fn filters(result: &Earliest, out: &mut impl Write) -> anyhow::Result<()> {
    if let Some(gender) = result.gender {
        let who = gender.label();
        let text = tr!(
            en: "Showing {who} practitioners only.",
            de: "Es werden nur {who} angezeigt.",
            fr: "Résultats limités aux {who}.",
            it: "Risultati limitati a: {who}.",
        );
        writeln!(out, "{text}")?;
    }
    if let Some(radius) = result.radius {
        let text = tr!(
            en: "Within {radius} km of the location only.",
            de: "Nur im Umkreis von {radius} km.",
            fr: "Uniquement dans un rayon de {radius} km.",
            it: "Solo entro {radius} km dal luogo indicato.",
        );
        writeln!(out, "{text}")?;
    }
    let types = clean(&result.appointment_types.join(&or()));
    let new = result.new_patient.then(|| {
        tr!(
            en: "new patients",
            de: "neue Patienten",
            fr: "nouveaux patients",
            it: "nuovi pazienti",
        )
    });
    let age = result.age.as_ref().map(|text| {
        let age = Age::parse(text).map_or_else(|| text.clone(), Age::label);
        tr!(
            en: "age {age}",
            de: "Alter {age}",
            fr: "âge : {age}",
            it: "età: {age}",
        )
    });
    let insurance = result.insurance.map(|one| {
        let kind = one.label();
        tr!(
            en: "{kind} insurance",
            de: "{kind} versichert",
            fr: "assurance {kind}",
            it: "assicurazione {kind}",
        )
    });
    let only = join(&[
        Some(&types),
        new.as_deref(),
        age.as_deref(),
        insurance.as_deref(),
    ]);
    if !only.is_empty() {
        let excluded = result.excluded;
        let text = tr!(
            en: "Filter: {only} ({excluded} without a match)",
            de: "Filter: {only} ({excluded} ohne Treffer)",
            fr: "Filtre : {only} ({excluded} sans correspondance)",
            it: "Filtro: {only} ({excluded} senza corrispondenze)",
        );
        writeln!(out, "{text}")?;
    }
    hidden(result.blocked, out)?;
    if let (Some(hours), Some(until)) = (&result.hours, result.until) {
        let (when, until) = (when(hours), day(until));
        let text = tr!(
            en: "Only appointments {when}, until {until}.",
            de: "Nur Termine {when}, spätestens am {until}.",
            fr: "Uniquement les rendez-vous {when}, jusqu'au {until}.",
            it: "Solo appuntamenti {when}, fino al {until}.",
        );
        writeln!(out, "{text}")?;
    }
    if !result.complete {
        let hint = tr!(
            en: "There may be earlier appointments. Use --limit to check more practitioners.",
            de: "Möglicherweise gibt es frühere Termine. Mit --limit prüfen Sie mehr Behandler.",
            fr: "Il existe peut-être des rendez-vous plus tôt. Vérifiez davantage de praticiens avec --limit.",
            it: "Potrebbero esserci appuntamenti prima. Usa --limit per controllare più professionisti.",
        );
        writeln!(out, "{hint}")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use doctolib_core::Lang;
    use doctolib_core::model::{Appointment, TypeName};

    use super::super::tests::{dentist, erika, printed, town};
    use super::*;

    #[test]
    fn prints_available_slots() {
        let mut result = Slots {
            name: "Dr. Erika Muster".into(),
            appointment_type: TypeName {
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
            "nothing available in the 7 days from 2027-01-20\n  next available: \
             2027-02-01 08:00"
        );
        result.next_slot = None;
        result.not_yet_open = true;
        assert_eq!(
            print(&result),
            "not open for booking yet in the 7 days from 2027-01-20"
        );
    }

    #[test]
    fn marks_substitutes_and_requests() {
        let time = |hour: u32| format!("2027-01-21T{hour}:30:00.000+01:00");
        let result = Slots {
            name: "Praxis Muster".into(),
            appointment_type: TypeName {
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
                        2027-01-21 15:30  (substitute: Dr. Max Beispiel; on request, to be confirmed by the practice)\n";
        assert!(text.contains(expected), "{text}");
    }

    #[test]
    fn describes_the_requested_hours() {
        let result = Slots {
            name: "Praxis Muster".into(),
            appointment_type: TypeName {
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
            specialty: dentist(),
            location: town(),
            checked: 10,
            total: 20,
            within: None,
            gender: None,
            radius: None,
            insurance: None,
            new_patient: false,
            age: None,
            appointment_types: Vec::new(),
            hours: None,
            until: None,
            reach: None,
            excluded: 0,
            blocked: 0,
            complete: false,
            appointments: vec![Appointment {
                time: "2027-01-21T13:30:00.000+01:00".into(),
                substitute: None,
                on_request: false,
                practitioner: erika(),
            }],
        };
        let text = printed(|out| earliest(&result, out));
        let start = "Zahnarzt, Musterstadt: checked 10 of 20\nThere may be earlier \
                     appointments. Use --limit to check more practitioners.\n\n2027-01-21 13:30\nDr. Erika Muster";
        assert!(text.starts_with(start), "{text}");
        result.appointments[0].substitute = Some("Dr. Max Beispiel".into());
        result.appointments[0].on_request = true;
        let text = printed(|out| earliest(&result, out));
        let expected = "13:30\n  substitute: Dr. Max Beispiel\n  on request, to be";
        assert!(text.contains(expected), "{text}");
        result.appointments.clear();
        let text = printed(|out| earliest(&result, out));
        assert!(
            text.ends_with("check more practitioners.\nNo appointments available.\n"),
            "{text}"
        );
        result.complete = true;
        result.within = Some(3);
        result.gender = Some(doctolib_core::Gender::Male);
        result.insurance = Some(doctolib_core::Insurance::Public);
        result.new_patient = true;
        result.age = Some("6 years".into());
        result.excluded = 2;
        result.blocked = 3;
        result.hours = Some(Hours {
            after: Some(jiff::civil::time(9, 0, 0, 0)),
            before: Some(jiff::civil::time(12, 0, 0, 0)),
            weekdays: vec![doctolib_core::Weekday::Mon, doctolib_core::Weekday::Fri],
        });
        result.until = Some(jiff::civil::date(2027, 3, 20));
        result.radius = Some(10);
        let text = printed(|out| earliest(&result, out));
        let expected = "checked 10 of 20 with availability in the next 3 days\n\
                        Showing male practitioners only.\n\
                        Within 10 km of the location only.\n\
                        Filter: new patients, age 6 years, public insurance (2 without a match)\n\
                        Hidden by your blocklist: 3 (use --include-blocked to show)\n\
                        Only appointments from 09:00 before 12:00 on mon, fri, until 2027-03-20.\n\
                        No appointments available.\n";
        assert!(text.ends_with(expected), "{text}");
        result.insurance = None;
        result.new_patient = false;
        result.age = None;
        result.appointment_types = vec!["Sprechstunde".into()];
        let text = printed(|out| earliest(&result, out));
        let expected = "\nFilter: Sprechstunde (2 without a match)\n";
        assert!(text.contains(expected), "{text}");
    }

    #[test]
    fn describes_hours_in_all_languages() {
        let hours = |after: Option<i8>, before: Option<i8>, weekdays| Hours {
            after: after.map(|hour| jiff::civil::time(hour, 0, 0, 0)),
            before: before.map(|hour| jiff::civil::time(hour, 0, 0, 0)),
            weekdays,
        };
        let days = vec![doctolib_core::Weekday::Mon, doctolib_core::Weekday::Fri];
        let all = [
            hours(Some(9), Some(12), days.clone()),
            hours(Some(17), None, Vec::new()),
            hours(None, Some(12), Vec::new()),
            hours(None, None, days),
        ];
        for (lang, expected) in [
            (
                Lang::En,
                [
                    "from 09:00 before 12:00 on mon, fri",
                    "from 17:00",
                    "before 12:00",
                    "on mon, fri",
                ],
            ),
            (
                Lang::De,
                [
                    "von 09:00 bis 12:00 Uhr am Mo, Fr",
                    "ab 17:00 Uhr",
                    "vor 12:00 Uhr",
                    "am Mo, Fr",
                ],
            ),
            (
                Lang::Fr,
                [
                    "de 09:00 à 12:00 les lun., ven.",
                    "à partir de 17:00",
                    "avant 12:00",
                    "les lun., ven.",
                ],
            ),
            (
                Lang::It,
                [
                    "dalle 09:00 alle 12:00 nei giorni lun, ven",
                    "dalle 17:00",
                    "prima delle 12:00",
                    "nei giorni lun, ven",
                ],
            ),
        ] {
            assert_eq!(lang.within(|| all.each_ref().map(when)), expected);
        }
    }

    #[test]
    fn prints_the_earliest_appointments_in_all_languages() {
        let result = Earliest {
            specialty: dentist(),
            location: town(),
            checked: 10,
            total: 20,
            within: Some(3),
            gender: Some(doctolib_core::Gender::Male),
            radius: Some(10),
            insurance: Some(doctolib_core::Insurance::Public),
            new_patient: true,
            age: Some("6 years".into()),
            appointment_types: vec!["Kontrolle".into(), "Prophylaxe".into()],
            hours: Some(Hours {
                after: Some(jiff::civil::time(17, 0, 0, 0)),
                ..Hours::default()
            }),
            until: Some(jiff::civil::date(2027, 3, 20)),
            reach: None,
            excluded: 2,
            blocked: 0,
            complete: false,
            appointments: Vec::new(),
        };
        for (lang, expected) in [
            (
                Lang::De,
                "Zahnarzt, Musterstadt: 10 von 20 mit freien Terminen in den nächsten 3 Tagen geprüft\n\
                 Es werden nur Männer angezeigt.\n\
                 Nur im Umkreis von 10 km.\n\
                 Filter: Kontrolle oder Prophylaxe, neue Patienten, Alter 6 Jahre, gesetzlich versichert \
                 (2 ohne Treffer)\n\
                 Nur Termine ab 17:00 Uhr, spätestens am 20.03.2027.\n\
                 Möglicherweise gibt es frühere Termine. Mit --limit prüfen Sie mehr Behandler.\n\
                 Keine freien Termine.\n",
            ),
            (
                Lang::Fr,
                "Zahnarzt, Musterstadt : 10 vérifiés sur 20 ayant des disponibilités dans les 3 \
                 prochains jours\n\
                 Résultats limités aux hommes.\n\
                 Uniquement dans un rayon de 10 km.\n\
                 Filtre : Kontrolle ou Prophylaxe, nouveaux patients, âge : 6 ans, assurance publique \
                 (2 sans correspondance)\n\
                 Uniquement les rendez-vous à partir de 17:00, jusqu'au 20/03/2027.\n\
                 Il existe peut-être des rendez-vous plus tôt. Vérifiez davantage de praticiens avec \
                 --limit.\n\
                 Aucun rendez-vous disponible.\n",
            ),
            (
                Lang::It,
                "Zahnarzt, Musterstadt: 10 controllati su 20 con disponibilità nei prossimi 3 giorni\n\
                 Risultati limitati a: uomini.\n\
                 Solo entro 10 km dal luogo indicato.\n\
                 Filtro: Kontrolle o Prophylaxe, nuovi pazienti, età: 6 anni, assicurazione pubblica \
                 (2 senza corrispondenze)\n\
                 Solo appuntamenti dalle 17:00, fino al 20/03/2027.\n\
                 Potrebbero esserci appuntamenti prima. Usa --limit per controllare più professionisti.\n\
                 Nessun appuntamento disponibile.\n",
            ),
        ] {
            let text = lang.within(|| printed(|out| earliest(&result, out)));
            assert_eq!(text, expected);
        }
    }
}
