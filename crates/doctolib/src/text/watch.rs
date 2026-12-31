//! Text output of `watch`.

use std::io::Write;

use doctolib_core::{day, tr};

use super::{clean, join, kilometers, label, minute};
use crate::watch::{Checked, Listed, Results, Watches};

pub(crate) fn watches(result: &Watches, out: &mut impl Write) -> anyhow::Result<()> {
    if result.watches.is_empty() {
        let none = tr!(
            en: "No saved searches.",
            de: "Keine gespeicherten Suchen.",
            fr: "Aucune recherche enregistrée.",
            it: "Nessuna ricerca salvata.",
        );
        writeln!(out, "{none}")?;
    }
    for watch in &result.watches {
        let until = watch.until.map(|last| {
            let last = day(last);
            tr!(
                en: ", until {last}",
                de: ", bis {last}",
                fr: ", jusqu'au {last}",
                it: ", fino al {last}",
            )
        });
        let (title, until) = (clean(&watch.title), until.unwrap_or_default());
        writeln!(out, "{}  {title}{until}", watch.id)?;
    }
    Ok(())
}

pub(crate) fn saved(result: &Listed, out: &mut impl Write) -> anyhow::Result<()> {
    let (id, title) = (result.id, clean(&result.title));
    let text = tr!(
        en: "Saved as {id}: {title}",
        de: "Gespeichert als {id}: {title}",
        fr: "Enregistrée sous le numéro {id} : {title}",
        it: "Salvata con il numero {id}: {title}",
    );
    writeln!(out, "{text}")?;
    Ok(())
}

pub(crate) fn removed(result: &Listed, out: &mut impl Write) -> anyhow::Result<()> {
    let (id, title) = (result.id, clean(&result.title));
    let text = tr!(
        en: "Deleted {id}: {title}",
        de: "{id} gelöscht: {title}",
        fr: "Recherche {id} supprimée : {title}",
        it: "Ricerca {id} eliminata: {title}",
    );
    writeln!(out, "{text}")?;
    Ok(())
}

/// Maximum number of new appointments to print per saved search.
const NEWS: usize = 10;

/// Prints nothing if there is nothing new, so that cron doesn't send an email.
pub(crate) fn news(result: &Results, out: &mut impl Write) -> anyhow::Result<()> {
    for Checked {
        id,
        title,
        new,
        over,
        error,
    } in &result.results
    {
        let title = label(&clean(title));
        if let Some(error) = error {
            writeln!(out, "{id}  {title}{}", clean(&error.error))?;
        } else if *over {
            let how = format!("doctolib watch remove {id}");
            let text = tr!(
                en: "expired, delete it with `{how}`",
                de: "abgelaufen, löschen Sie sie mit `{how}`",
                fr: "expirée, supprimez-la avec `{how}`",
                it: "scaduta, eliminala con `{how}`",
            );
            writeln!(out, "{id}  {title}{text}")?;
        } else if !new.is_empty() {
            let count = new.len();
            let text = tr!(
                en: "{count} new",
                de: "{count} neu",
                fr: "{count} nouveaux",
                it: "{count} nuovi",
            );
            writeln!(out, "{id}  {title}{text}")?;
        }
        for found in new.iter().take(NEWS) {
            let distance = found.distance.map(kilometers);
            let on_request = found.on_request.then(|| {
                tr!(
                    en: "on request",
                    de: "auf Anfrage",
                    fr: "sur demande",
                    it: "su richiesta",
                )
            });
            let parts = [
                Some(&*found.name),
                found.appointment_type.as_deref(),
                distance.as_deref(),
                on_request.as_deref(),
            ];
            writeln!(out, "  {}  {}", minute(&found.time), join(&parts))?;
            writeln!(out, "    {}", clean(found.url.as_deref().unwrap_or("-")))?;
        }
        let more = new.len().saturating_sub(NEWS);
        if more > 0 {
            let text = tr!(
                en: "and {more} more",
                de: "und {more} weitere",
                fr: "et {more} de plus",
                it: "e altri {more}",
            );
            writeln!(out, "  {text}")?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::tests::printed;
    use super::*;
    use crate::watch::News;

    #[test]
    fn prints_new_appointments() {
        let found = News {
            time: "2027-01-21T13:30:00.000+01:00".into(),
            name: "Dr. Erika Muster".into(),
            appointment_type: Some("Kontrolle".into()),
            on_request: true,
            address: None,
            distance: Some(3.24),
            url: Some("https://www.doctolib.de/x".into()),
        };
        let checked = |id, new, over| Checked {
            id,
            title: "Zahnarzt".into(),
            new,
            over,
            error: None,
        };
        let results = vec![
            checked(1, vec![found; 12], false),
            checked(2, Vec::new(), false),
            checked(3, Vec::new(), true),
        ];
        let text = printed(|out| news(&Results { results }, out));
        let start = "1  Zahnarzt: 12 new\n  2027-01-21 13:30  Dr. Erika Muster, Kontrolle, 3.2 km, on request\n    \
                     https://www.doctolib.de/x\n";
        assert!(text.starts_with(start), "{text}");
        let end = "  and 2 more\n3  Zahnarzt: expired, delete it with `doctolib watch remove 3`\n";
        assert!(text.ends_with(end), "{text}");
    }
}
