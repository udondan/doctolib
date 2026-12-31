//! Text output of `documents`.

use std::io::Write;

use doctolib_core::model::Documents;

use super::{clean, join};
use crate::documents::{Saved, short};

pub(crate) fn documents(result: &Documents, out: &mut impl Write) -> anyhow::Result<()> {
    if result.documents.is_empty() {
        return Ok(writeln!(out, "No documents.")?);
    }
    for one in &result.documents {
        let day = one
            .day()
            .map_or_else(|| one.created.clone(), |day| day.to_string());
        let person = one.patient.as_ref().map(|name| format!("for {name}"));
        let unread = one.unread.then_some("unread");
        let uploaded = one.uploaded.then_some("uploaded by you");
        let title = one.title.as_deref();
        let from = one.from.as_deref().filter(|_| !one.uploaded);
        let details = [one.kind.as_deref(), title, from, person.as_deref()];
        let details = [&details[..], &[uploaded, unread]].concat();
        writeln!(out, "{}  {day}  {}", clean(short(&one.id)), join(&details))?;
    }
    Ok(())
}

pub(crate) fn saved_files(result: &Saved, out: &mut impl Write) -> anyhow::Result<()> {
    if result.files.is_empty() {
        return Ok(writeln!(out, "No documents.")?);
    }
    for file in &result.files {
        let done = if file.existed {
            "Already exists"
        } else {
            "Saved"
        };
        writeln!(out, "{done}: {}", file.path)?;
    }
    Ok(())
}
