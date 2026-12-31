//! Text output of `profile`.

use std::io::Write;

use doctolib_core::age::{self, AgeLimit};
use doctolib_core::model::{AppointmentType, ProfileDetails};
use doctolib_core::{Insurance, tr};

use super::{address, clean, insurance, join, labeled, languages, no_new_patients, price};

/// Which insurance types an appointment type doesn't accept for new patients.
pub(super) fn closed_to_new_patients(kind: &AppointmentType) -> Option<String> {
    let closed = |insurance: &Insurance| {
        let insured = kind.insurances.iter().any(|i| i == insurance.name());
        (insured || kind.insurances.is_empty())
            && kind.calendars(Some(*insurance), true, None).is_empty()
    };
    let all = [Insurance::Public, Insurance::Private];
    let names: Vec<_> = all
        .iter()
        .filter(|i| closed(i))
        .map(|i| i.label())
        .collect();
    (!names.is_empty()).then(|| format!("{} ({})", no_new_patients(), names.join(", ")))
}

/// Formats the age limits of an appointment type, e.g. `up to 18 years`. They
/// may depend on the insurance.
pub(super) fn ages(kind: &AppointmentType) -> Option<String> {
    let known = |name: &&str| {
        let all = &kind.insurances;
        all.is_empty() || all.iter().any(|one| one == name)
    };
    let names = [Insurance::Public, Insurance::Private].map(Insurance::name);
    let names = names.into_iter().filter(known);
    let ages: Vec<_> = names.map(|name| (name, ages_with(kind, name))).collect();
    let (_, first) = ages.first()?;
    if ages.iter().all(|(_, text)| text == first) {
        return first.clone();
    }
    let ages = ages.iter().filter_map(|(name, text)| {
        let text = text.as_ref()?;
        Some(format!("{text} ({})", insurance(name)))
    });
    Some(ages.collect::<Vec<_>>().join(", "))
}

/// Formats the age limits for one insurance type.
fn ages_with(kind: &AppointmentType, insurance: &str) -> Option<String> {
    let applies = |limit: &&AgeLimit| limit.insurance.as_deref().is_none_or(|i| i == insurance);
    let limits: Vec<_> = kind.ages.iter().filter(applies).collect();
    let every = |limit: &&AgeLimit| {
        let mut ids = kind.agenda_ids.iter();
        ids.all(|id| limit.agenda_ids.contains(id))
    };
    if !limits.iter().all(every) {
        return Some(tr!(
            en: "age limits in some calendars",
            de: "Altersgrenzen in manchen Kalendern",
            fr: "limites d'âge dans certains agendas",
            it: "limiti di età in alcuni calendari",
        ));
    }
    let from = limits.iter().filter_map(|limit| limit.from_months);
    let to = limits.iter().filter_map(|limit| limit.to_months);
    let from = from.max().map(|months| match months % 12 {
        0 => age::years(months / 12),
        _ => age::months(months),
    });
    let to = to.min().map(|months| match (months + 1) % 12 {
        0 => age::years((months + 1) / 12 - 1),
        _ => age::months(months),
    });
    Some(match (from, to) {
        (Some(from), Some(to)) => tr!(
            en: "{from} to {to}",
            de: "{from} bis {to}",
            fr: "de {from} à {to}",
            it: "da {from} a {to}",
        ),
        (Some(from), None) => tr!(
            en: "{from} and older",
            de: "ab {from}",
            fr: "à partir de {from}",
            it: "da {from} in su",
        ),
        (None, Some(to)) => tr!(
            en: "up to {to}",
            de: "bis {to}",
            fr: "jusqu'à {to}",
            it: "fino a {to}",
        ),
        (None, None) => return None,
    })
}

/// Shortens a long text to fit on one line.
pub(super) fn shortened(text: &str) -> String {
    const LENGTH: usize = 300;
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= LENGTH {
        return line;
    }
    let start: String = line.chars().take(LENGTH).collect();
    let words = start.rsplit_once(' ').map_or(&*start, |(words, _)| words);
    tr!(
        en: "{words} … (use -o json for the full text)",
        de: "{words} … (vollständiger Text mit -o json)",
        fr: "{words} … (texte complet avec -o json)",
        it: "{words} … (testo completo con -o json)",
    )
}

pub(crate) fn profile(result: &ProfileDetails, out: &mut impl Write) -> anyhow::Result<()> {
    let title = join(&[Some(&result.name), result.specialty.as_deref()]);
    writeln!(out, "{title}\n  {}", result.url)?;
    for practice in &result.practices {
        let place = address(&practice.address);
        let details = [
            practice.name.as_deref(),
            Some(&*place),
            practice.phone.as_deref(),
        ];
        writeln!(out, "  {}", join(&details))?;
        for opening in &practice.opening_hours {
            let (day, ranges) = (opening.day.label(), opening.ranges.join(", "));
            writeln!(out, "    {day}  {}", clean(&ranges))?;
        }
        labeled(
            &tr!(en: "payment", de: "Zahlung", fr: "paiement", it: "pagamento"),
            &practice.payment.join(", "),
            "    ",
            out,
        )?;
        labeled(
            &tr!(
                en: "transit",
                de: "Anfahrt",
                fr: "transports",
                it: "mezzi pubblici",
            ),
            &practice.stations.join("; "),
            "    ",
            out,
        )?;
        labeled(
            &tr!(en: "access", de: "Zugang", fr: "accès", it: "accesso"),
            &practice.access.join(", "),
            "    ",
            out,
        )?;
    }
    labeled(&languages(), &result.languages.join(", "), "  ", out)?;
    let website = result.website.as_deref().unwrap_or_default();
    labeled(
        &tr!(en: "website", de: "Website", fr: "site web", it: "sito web"),
        website,
        "  ",
        out,
    )?;
    let description = result.description.as_deref().unwrap_or_default();
    labeled(
        &tr!(en: "about", de: "Beschreibung", fr: "présentation", it: "presentazione"),
        &shortened(description),
        "  ",
        out,
    )?;
    let missing = result.details_error.as_deref().unwrap_or_default();
    labeled(
        &tr!(
            en: "opening hours and other details not available",
            de: "Sprechzeiten und weitere Angaben nicht verfügbar",
            fr: "horaires et autres informations indisponibles",
            it: "orari e altre informazioni non disponibili",
        ),
        missing,
        "  ",
        out,
    )?;
    let title = tr!(
        en: "Appointment types:",
        de: "Terminarten:",
        fr: "Motifs de consultation :",
        it: "Prestazioni:",
    );
    writeln!(out, "\n{title}")?;
    for kind in &result.appointment_types {
        let insurances = kind.insurances.iter().map(|name| insurance(name));
        let insurances = insurances.collect::<Vec<_>>().join(", ");
        let insurances = Some(insurances).filter(|list| !list.is_empty());
        let insurances = insurances.map(|list| format!(" [{list}]"));
        let name = format!("{}{}", kind.name, insurances.unwrap_or_default());
        let closed = closed_to_new_patients(kind);
        let price = price(kind.price);
        let ages = ages(kind);
        let details = [&Some(name), &ages, &price, &closed];
        let details = join(&details.map(Option::as_deref));
        writeln!(out, "  {}  {details}", kind.id)?;
    }
    Ok(())
}
