//! Plain text output for the terminal.

mod booking;
mod documents;
mod profile;
mod slots;
mod watch;

use std::io::Write;

use crate::account::SignedOut;
use crate::blocklist::{Blocklist, Entry};
use doctolib_core::model::{Address, ErrorBody, Lookup, Price, Search, SearchResult, SignedIn};
use doctolib_core::{Insurance, Lang, day, number, tr};
use jiff::civil::DateTime;

pub(crate) use booking::{appointments, booked, canceled, more_on_website, own, people, plan};
pub(crate) use documents::{documents, saved_files};
pub(crate) use profile::profile;
pub(crate) use slots::{earliest, slots};
pub(crate) use watch::{news, removed, saved, watches};

/// A label followed by a colon, with the space that French puts before it.
fn label(name: &str) -> String {
    tr!(en: "{name}: ", de: "{name}: ", fr: "{name} : ", it: "{name}: ")
}

/// Removes control characters, so that text from Doctolib can't move the
/// cursor or change terminal settings.
pub(crate) fn clean(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

/// Joins alternatives.
pub(crate) fn or() -> String {
    tr!(en: " or ", de: " oder ", fr: " ou ", it: " o ")
}

/// Joins the non-empty parts with commas.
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
    let prefix = label(&tr!(
        en: "error",
        de: "Fehler",
        fr: "erreur",
        it: "errore",
    ));
    writeln!(out, "{prefix}{}", clean(&body.error))?;
    if body.candidates.is_empty() {
        return Ok(());
    }
    let times = body.status == "slot_taken";
    let hint = if times {
        tr!(
            en: "Available that day:",
            de: "An diesem Tag verfügbar:",
            fr: "Disponibles ce jour-là :",
            it: "Disponibili quel giorno:",
        )
    } else {
        tr!(
            en: "Choose one with --type:",
            de: "Wählen Sie eine mit --type aus:",
            fr: "Choisissez-en un avec --type :",
            it: "Scegline una con --type:",
        )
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

pub(crate) fn lookup(result: &Lookup, out: &mut impl Write) -> anyhow::Result<()> {
    if result.specialties.is_empty() && result.profiles.is_empty() {
        let none = tr!(
            en: "No results.",
            de: "Keine Ergebnisse.",
            fr: "Aucun résultat.",
            it: "Nessun risultato.",
        );
        writeln!(out, "{none}")?;
    }
    for keyword in &result.specialties {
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

/// Mentions results hidden by the blocklist, so that users don't wonder where
/// they went.
fn hidden(blocked: usize, out: &mut impl Write) -> anyhow::Result<()> {
    if blocked > 0 {
        let text = tr!(
            en: "Hidden by your blocklist: {blocked} (use --include-blocked to show)",
            de: "Durch Ihre Sperrliste ausgeblendet: {blocked} (mit --include-blocked anzeigen)",
            fr: "Masqués par votre liste de blocage : {blocked} (affichez-les avec --include-blocked)",
            it: "Nascosti dalla tua lista dei bloccati: {blocked} (mostrali con --include-blocked)",
        );
        writeln!(out, "{text}")?;
    }
    Ok(())
}

fn entry(entry: &Entry, out: &mut impl Write) -> anyhow::Result<()> {
    writeln!(out, "{}\n  {}", clean(&entry.name), clean(&entry.url))?;
    if let Some(note) = &entry.note {
        let prefix = label(&tr!(
            en: "note",
            de: "Notiz",
            fr: "note",
            it: "nota",
        ));
        writeln!(out, "  {prefix}{}", clean(note))?;
    }
    Ok(())
}

pub(crate) fn blocklist(list: &Blocklist, out: &mut impl Write) -> anyhow::Result<()> {
    if list.blocked.is_empty() {
        let text = tr!(
            en: "Your blocklist is empty.",
            de: "Ihre Sperrliste ist leer.",
            fr: "Votre liste de blocage est vide.",
            it: "La tua lista dei bloccati è vuota.",
        );
        writeln!(out, "{text}")?;
    }
    for found in &list.blocked {
        entry(found, out)?;
    }
    Ok(())
}

pub(crate) fn blocked(result: &Entry, out: &mut impl Write) -> anyhow::Result<()> {
    let prefix = label(&tr!(
        en: "Blocked",
        de: "Gesperrt",
        fr: "Bloqué",
        it: "Bloccato",
    ));
    writeln!(out, "{prefix}{}", clean(&result.name))?;
    Ok(())
}

pub(crate) fn unblocked(result: &Entry, out: &mut impl Write) -> anyhow::Result<()> {
    let prefix = label(&tr!(
        en: "Unblocked",
        de: "Entsperrt",
        fr: "Débloqué",
        it: "Sbloccato",
    ));
    writeln!(out, "{prefix}{}", clean(&result.name))?;
    Ok(())
}

pub(crate) fn search(result: &Search, out: &mut impl Write) -> anyhow::Result<()> {
    let specialty = clean(&result.specialty.name);
    let place = clean(&result.location.name);
    let (total, page) = (result.total, result.page);
    let title = if total == 1 {
        tr!(
            en: "{specialty}, {place}: {total} result, page {page}",
            de: "{specialty}, {place}: {total} Ergebnis, Seite {page}",
            fr: "{specialty}, {place} : {total} résultat, page {page}",
            it: "{specialty}, {place}: {total} risultato, pagina {page}",
        )
    } else {
        tr!(
            en: "{specialty}, {place}: {total} results, page {page}",
            de: "{specialty}, {place}: {total} Ergebnisse, Seite {page}",
            fr: "{specialty}, {place} : {total} résultats, page {page}",
            it: "{specialty}, {place}: {total} risultati, pagina {page}",
        )
    };
    writeln!(out, "{title}")?;
    if let Some(gender) = result.gender {
        let (count, name) = (result.results.len(), gender.label());
        let text = tr!(
            en: "{name} only: {count} on this page",
            de: "nur {name}: {count} auf dieser Seite",
            fr: "{name} uniquement : {count} sur cette page",
            it: "solo {name}: {count} in questa pagina",
        );
        writeln!(out, "{text}")?;
    }
    if let Some(radius) = result.radius {
        let count = result.results.len();
        let text = tr!(
            en: "within {radius} km: {count} on this page",
            de: "im Umkreis von {radius} km: {count} auf dieser Seite",
            fr: "dans un rayon de {radius} km : {count} sur cette page",
            it: "entro {radius} km: {count} in questa pagina",
        );
        writeln!(out, "{text}")?;
    }
    hidden(result.blocked, out)?;
    for found in &result.results {
        writeln!(out)?;
        practitioner(found, out)?;
    }
    Ok(())
}

/// Formats a price, e.g. `35 EUR`, `35 to 50 EUR` or `from 35 EUR`.
fn price(price: Option<Price>) -> Option<String> {
    let Price { from, to } = price?;
    let least = number(from);
    Some(match to {
        Some(to) if to > from => {
            let most = number(to);
            tr!(
                en: "{least} to {most} EUR",
                de: "{least} bis {most} €",
                fr: "de {least} à {most} €",
                it: "da {least} a {most} €",
            )
        }
        Some(_) => tr!(en: "{least} EUR", de: "{least} €", fr: "{least} €", it: "{least} €"),
        None => tr!(
            en: "from {least} EUR",
            de: "ab {least} €",
            fr: "à partir de {least} €",
            it: "da {least} €",
        ),
    })
}

/// Formats a distance, e.g. `3.2 km`.
fn kilometers(km: f64) -> String {
    format!("{} km", number(format_args!("{km:.1}")))
}

fn practitioner(found: &SearchResult, out: &mut impl Write) -> anyhow::Result<()> {
    let title = join(&[Some(&found.name), found.specialty.as_deref()]);
    writeln!(out, "{title}")?;
    let place = address(&found.address);
    let distance = found.distance.map(|km| format!("({})", kilometers(km)));
    let place = format!("{place} {}", distance.unwrap_or_default());
    if !place.trim().is_empty() {
        writeln!(out, "  {}", place.trim())?;
    }
    if !found.languages.is_empty() {
        labeled(&languages(), &found.languages.join(", "), "  ", out)?;
    }
    if let Some(sector) = &found.sector {
        labeled(
            &tr!(
                en: "sector",
                de: "Sektor",
                fr: "secteur",
                it: "settore",
            ),
            &sector.replace('_', " "),
            "  ",
            out,
        )?;
    }
    if let Some(kind) = &found.appointment_type {
        let regulars = (kind.new_patients == Some(false)).then(no_new_patients);
        let details = join(&[
            Some(&kind.name),
            price(kind.price).as_deref(),
            regulars.as_deref(),
        ]);
        labeled(
            &tr!(
                en: "appointment type",
                de: "Terminart",
                fr: "motif de consultation",
                it: "prestazione",
            ),
            &details,
            "  ",
            out,
        )?;
    } else {
        let none = tr!(
            en: "no online booking",
            de: "keine Online-Buchung",
            fr: "pas de prise de rendez-vous en ligne",
            it: "nessuna prenotazione online",
        );
        writeln!(out, "  {none}")?;
    }
    if let Some(url) = &found.url {
        writeln!(out, "  {url}")?;
    }
    Ok(())
}

/// Label for the languages someone speaks.
fn languages() -> String {
    tr!(en: "languages", de: "Sprachen", fr: "langues", it: "lingue")
}

fn no_new_patients() -> String {
    tr!(
        en: "no new patients",
        de: "keine neuen Patienten",
        fr: "pas de nouveaux patients",
        it: "nessun nuovo paziente",
    )
}

/// Name of an insurance type in the current language.
fn insurance(name: &str) -> String {
    Insurance::from_name(name).map_or_else(|| name.to_owned(), Insurance::label)
}

/// Formats a start time as `2027-01-21 13:30` or `21.01.2027 13:30`, given a
/// timestamp such as `2027-01-21T13:30:00.000+01:00`.
fn minute(time: &str) -> String {
    let start = time.get(..16).and_then(|start| start.parse().ok());
    if let Some(start) = start.filter(|_| Lang::current() != Lang::En) {
        let start: DateTime = start;
        return format!("{} {}", day(start.date()), start.strftime("%H:%M"));
    }
    clean(time).replace('T', " ").chars().take(16).collect()
}

pub(crate) fn signed_in(_: &SignedIn, out: &mut impl Write) -> anyhow::Result<()> {
    let text = tr!(
        en: "Signed in.",
        de: "Angemeldet.",
        fr: "Vous êtes connecté.",
        it: "Accesso effettuato.",
    );
    writeln!(out, "{text}")?;
    Ok(())
}

pub(crate) fn signed_out(result: &SignedOut, out: &mut impl Write) -> anyhow::Result<()> {
    let text = if result.removed {
        tr!(
            en: "Signed out.",
            de: "Abgemeldet.",
            fr: "Vous êtes déconnecté.",
            it: "Disconnessione effettuata.",
        )
    } else {
        tr!(
            en: "You weren't signed in.",
            de: "Sie waren nicht angemeldet.",
            fr: "Vous n'étiez pas connecté.",
            it: "Non avevi effettuato l'accesso.",
        )
    };
    writeln!(out, "{text}")?;
    if result.password_removed {
        let text = tr!(
            en: "Removed your saved email and password from the keychain.",
            de: "Ihre gespeicherte E-Mail-Adresse und Ihr Passwort wurden aus dem Schlüsselbund entfernt.",
            fr: "Votre adresse e-mail et votre mot de passe ont été supprimés du trousseau.",
            it: "L'email e la password salvate sono state rimosse dal portachiavi.",
        );
        writeln!(out, "{text}")?;
    }
    Ok(())
}

/// Prints a line with a label, unless the text is empty.
fn labeled(name: &str, text: &str, indent: &str, out: &mut impl Write) -> anyhow::Result<()> {
    if !text.is_empty() {
        writeln!(out, "{indent}{}{}", label(name), clean(text))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use doctolib_core::age::AgeLimit;
    use doctolib_core::model::{
        AppointmentType, Appointments, Area, Closed, Location, MatchedType, OwnAppointment,
        Practice, Profile, ProfileDetails, SpecialtyName,
    };

    use super::profile::ages;
    use super::*;

    #[test]
    fn prints_names_without_control_characters() {
        let result = Lookup {
            specialties: vec![SpecialtyName {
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
        lookup(&result, &mut out).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "zahnmedizin  Zahn[31marzt\n\
             \nDr. Erika Muster, Zahnärztin, Musterstadt\n  https://www.doctolib.de/x\n\
             \nPraxis Beispiel\n"
        );
    }

    #[test]
    fn reports_no_results() {
        let result = Lookup {
            specialties: Vec::new(),
            profiles: Vec::new(),
        };
        let mut out = Vec::new();
        lookup(&result, &mut out).unwrap();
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
            specialty: Some("Zahnärztin".into()),
            gender: Some(doctolib_core::Gender::Female),
            address: street(),
            distance: Some(3.24),
            languages: vec!["de".into(), "en".into()],
            telehealth: false,
            sector: Some("contracted_1".into()),
            appointment_type: Some(MatchedType {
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

    pub(super) fn town() -> Location {
        Location {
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

    pub(super) fn dentist() -> SpecialtyName {
        SpecialtyName {
            slug: "zahnmedizin".into(),
            name: "Zahnarzt".into(),
        }
    }

    #[test]
    fn prints_search_results() {
        let empty = SearchResult {
            name: "Praxis Beispiel".into(),
            specialty: None,
            gender: None,
            address: Address::default(),
            distance: None,
            languages: Vec::new(),
            sector: None,
            appointment_type: None,
            practice_id: None,
            url: None,
            ..erika()
        };
        let mut result = Search {
            specialty: dentist(),
            location: town(),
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
            text.contains("page 1\nfemale only: 1 on this page\n"),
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
        let text = print(doctolib_core::Error::AmbiguousType { candidates });
        let end = "more than one appointment type matches\n\nChoose one with --type:\n  1 \
                   Kontrolle\n  2 Schmerzen\n";
        assert!(text.ends_with(end), "{text}");
        let candidates = vec!["2027-01-21T13:30:00.000+01:00".into()];
        let text = print(doctolib_core::Error::SlotTaken { candidates });
        assert_eq!(
            text,
            "error: that slot isn't available\n\nAvailable that day:\n  2027-01-21 13:30\n"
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
    fn formats_age_limits() {
        let mut kind = AppointmentType {
            id: 1,
            name: "Kontrolle".into(),
            insurances: Vec::new(),
            price: None,
            agenda_ids: vec![2],
            practice_ids: vec![3],
            closed: Vec::new(),
            closed_to_new_patients: Vec::new(),
            ages: vec![limit(2, Some(1), None), limit(2, None, Some(8))],
        };
        let expected = "1 month to 8 months";
        assert_eq!(ages(&kind).as_deref(), Some(expected));
        kind.ages = vec![limit(2, None, Some(227)), limit(2, None, Some(300))];
        assert_eq!(ages(&kind).as_deref(), Some("up to 18 years"));
        // A limit for one insurance only, then different limits for both.
        let only = |insurance: &str, from| AgeLimit {
            insurance: Some(insurance.into()),
            ..limit(2, Some(from), None)
        };
        kind.ages = vec![only("public", 216)];
        let expected = "18 years and older (public)";
        assert_eq!(ages(&kind).as_deref(), Some(expected));
        kind.ages.push(only("private", 72));
        let expected = "18 years and older (public), 6 years and older (private)";
        assert_eq!(ages(&kind).as_deref(), Some(expected));
        kind.insurances = vec!["private".into()];
        assert_eq!(ages(&kind).as_deref(), Some("6 years and older"));
        kind.agenda_ids.push(3);
        let expected = "age limits in some calendars";
        assert_eq!(ages(&kind).as_deref(), Some(expected));
    }

    #[test]
    fn prints_profiles() {
        let result = ProfileDetails {
            details_error: Some("Doctolib is unavailable".into()),
            on_request: false,
            id: Some(9),
            name: "Dr. Erika Muster".into(),
            specialty: Some("Zahnärztin".into()),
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
            appointment_types: vec![
                AppointmentType {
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
                    closed_to_new_patients: vec![Closed {
                        insurance: Some("public".into()),
                        agenda_ids: vec![2],
                    }],
                    ages: vec![limit(2, Some(420), None)],
                },
                AppointmentType {
                    id: 4,
                    name: "Beratung".into(),
                    insurances: Vec::new(),
                    price: None,
                    agenda_ids: vec![2],
                    practice_ids: vec![3],
                    closed: Vec::new(),
                    closed_to_new_patients: Vec::new(),
                    ages: vec![limit(2, None, Some(227))],
                },
            ],
        };
        assert_eq!(
            printed(|out| profile(&result, out)),
            format!(
                "Dr. Erika Muster, Zahnärztin\n  https://www.doctolib.de/x\n  \
             Praxis Muster, Musterweg 1, 12345 Musterstadt\n    mon  08:00-12:00, 14:00-18:00\n    \
             payment: card\n    transit: U Musterplatz (U6)\n    \
             access: Erdgeschoss, Barrierefreier Zugang\n  languages: de, en\n  \
             about: Wort {}… (use -o json for the full text)\n  \
             opening hours and other details not available: Doctolib is unavailable\n\
             \nAppointment types:\n  1  Kontrolle [private, public], 35 years and older, 35 to 50.5 EUR, no new patients (public)\n  4  Beratung, up to 18 years\n",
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
            specialty: Some("Zahnärztin".into()),
            substitute: Some("Dr. Max Beispiel".into()),
            appointment_type: Some("Kontrolle".into()),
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
            has_more: true,
        };
        assert_eq!(
            printed(|out| appointments(&result, out)),
            "Confirmed:\n\n  2027-01-21 13:30, canceled\n  Dr. Erika Muster, Zahnärztin\n    \
             substitute: Dr. Max Beispiel\n    Kontrolle\n    for Mia Muster\n    \
             Musterweg 1, 12345 Musterstadt\n    https://www.doctolib.de/x\n\nYou have more upcoming appointments on the website.\n"
        );
        let text = printed(|out| booked(&result.confirmed[0], out));
        assert!(text.starts_with("Booked:\n"), "{text}");
        result.confirmed[0].pending = true;
        let text = printed(|out| booked(&result.confirmed[0], out));
        let expected = "Requested (still to be confirmed by the practice):\n";
        assert!(text.starts_with(expected), "{text}");
        result.confirmed.clear();
        result.has_more = false;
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
        assert_eq!(out(false), "You weren't signed in.\n");
    }

    #[test]
    fn prints_search_results_in_all_languages() {
        let result = Search {
            specialty: dentist(),
            location: town(),
            total: 1,
            page: 1,
            gender: Some(doctolib_core::Gender::Female),
            radius: Some(10),
            blocked: 2,
            results: vec![erika()],
        };
        for (lang, expected) in [
            (
                Lang::De,
                "Zahnarzt, Musterstadt: 1 Ergebnis, Seite 1\n\
                 nur Frauen: 1 auf dieser Seite\n\
                 im Umkreis von 10 km: 1 auf dieser Seite\n\
                 Durch Ihre Sperrliste ausgeblendet: 2 (mit --include-blocked anzeigen)\n\
                 \nDr. Erika Muster, Zahnärztin\n  Musterweg 1, 12345 Musterstadt (3,2 km)\n  \
                 Sprachen: de, en\n  Sektor: contracted 1\n  \
                 Terminart: Kontrolle, 35 €, keine neuen Patienten\n  https://www.doctolib.de/x\n",
            ),
            (
                Lang::Fr,
                "Zahnarzt, Musterstadt : 1 résultat, page 1\n\
                 femmes uniquement : 1 sur cette page\n\
                 dans un rayon de 10 km : 1 sur cette page\n\
                 Masqués par votre liste de blocage : 2 (affichez-les avec --include-blocked)\n\
                 \nDr. Erika Muster, Zahnärztin\n  Musterweg 1, 12345 Musterstadt (3,2 km)\n  \
                 langues : de, en\n  secteur : contracted 1\n  \
                 motif de consultation : Kontrolle, 35 €, pas de nouveaux patients\n  \
                 https://www.doctolib.de/x\n",
            ),
            (
                Lang::It,
                "Zahnarzt, Musterstadt: 1 risultato, pagina 1\n\
                 solo donne: 1 in questa pagina\n\
                 entro 10 km: 1 in questa pagina\n\
                 Nascosti dalla tua lista dei bloccati: 2 (mostrali con --include-blocked)\n\
                 \nDr. Erika Muster, Zahnärztin\n  Musterweg 1, 12345 Musterstadt (3,2 km)\n  \
                 lingue: de, en\n  settore: contracted 1\n  \
                 prestazione: Kontrolle, 35 €, nessun nuovo paziente\n  https://www.doctolib.de/x\n",
            ),
        ] {
            let text = lang.within(|| printed(|out| search(&result, out)));
            assert_eq!(text, expected);
        }
    }

    #[test]
    fn prints_errors_in_all_languages() {
        let taken = doctolib_core::Error::SlotTaken {
            candidates: vec!["2027-01-21T13:30:00.000+01:00".into()],
        };
        for (lang, expected) in [
            (
                Lang::De,
                "Fehler: Dieser Termin ist nicht verfügbar\n\nAn diesem Tag verfügbar:\n  \
                 21.01.2027 13:30\n",
            ),
            (
                Lang::Fr,
                "erreur : ce créneau n'est pas disponible\n\nDisponibles ce jour-là :\n  \
                 21/01/2027 13:30\n",
            ),
            (
                Lang::It,
                "errore: questo orario non è disponibile\n\nDisponibili quel giorno:\n  \
                 21/01/2027 13:30\n",
            ),
        ] {
            let text = lang.within(|| printed(|out| error(&taken.body(), out)));
            assert_eq!(text, expected);
        }
    }

    #[test]
    fn keeps_times_it_cannot_read() {
        let time = "2027-01-21T13:30:00.000+01:00";
        assert_eq!(Lang::De.within(|| minute(time)), "21.01.2027 13:30");
        assert_eq!(Lang::De.within(|| minute("soon")), "soon");
        assert_eq!(insurance("other"), "other");
        assert_eq!(Lang::Fr.within(|| insurance("private")), "privée");
    }
}
