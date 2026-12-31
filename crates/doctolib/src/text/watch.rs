//! Text output of `watch`.

use std::io::Write;

use super::{clean, join, minute};
use crate::watch::{Checked, Listed, Results, Watches};

pub(crate) fn watches(result: &Watches, out: &mut impl Write) -> anyhow::Result<()> {
    if result.watches.is_empty() {
        writeln!(out, "No saved searches.")?;
    }
    for watch in &result.watches {
        let until = watch.until.map(|day| format!(", until {day}"));
        let (title, until) = (clean(&watch.title), until.unwrap_or_default());
        writeln!(out, "{}  {title}{until}", watch.id)?;
    }
    Ok(())
}

pub(crate) fn saved(result: &Listed, out: &mut impl Write) -> anyhow::Result<()> {
    let (id, title) = (result.id, clean(&result.title));
    writeln!(out, "Saved as {id}: {title}")?;
    Ok(())
}

pub(crate) fn removed(result: &Listed, out: &mut impl Write) -> anyhow::Result<()> {
    let (id, title) = (result.id, clean(&result.title));
    writeln!(out, "Deleted {id}: {title}")?;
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
        let title = clean(title);
        if let Some(error) = error {
            writeln!(out, "{id}  {title}: {}", clean(&error.error))?;
        } else if *over {
            let how = format!("doctolib watch remove {id}");
            writeln!(out, "{id}  {title}: expired, delete it with `{how}`")?;
        } else if !new.is_empty() {
            writeln!(out, "{id}  {title}: {} new", new.len())?;
        }
        for found in new.iter().take(NEWS) {
            let distance = found.distance.map(|km| format!("{km:.1} km"));
            let parts = [
                Some(&*found.name),
                found.appointment_type.as_deref(),
                distance.as_deref(),
                found.on_request.then_some("on request"),
            ];
            writeln!(out, "  {}  {}", minute(&found.time), join(&parts))?;
            writeln!(out, "    {}", clean(found.url.as_deref().unwrap_or("-")))?;
        }
        let more = new.len().saturating_sub(NEWS);
        if more > 0 {
            writeln!(out, "  and {more} more")?;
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
