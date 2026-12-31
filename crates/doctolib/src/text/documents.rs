//! Text output of `documents`.

use std::io::Write;

use doctolib_core::model::Documents;
use doctolib_core::{day, tr};

use super::booking::for_whom;
use super::{clean, join, label};
use crate::documents::{Saved, short};

fn none() -> String {
    tr!(
        en: "No documents.",
        de: "Keine Dokumente.",
        fr: "Aucun document.",
        it: "Nessun documento.",
    )
}

pub(crate) fn documents(result: &Documents, out: &mut impl Write) -> anyhow::Result<()> {
    if result.documents.is_empty() {
        return Ok(writeln!(out, "{}", none())?);
    }
    for one in &result.documents {
        let when = one.day().map_or_else(|| one.created.clone(), day);
        let person = one
            .patient
            .as_ref()
            .map(|name| format!("{}{name}", for_whom()));
        let unread = one
            .unread
            .then(|| tr!(en: "unread", de: "ungelesen", fr: "non lu", it: "non letto"));
        let uploaded = one.uploaded.then(|| {
            tr!(
                en: "uploaded by you",
                de: "von Ihnen hochgeladen",
                fr: "envoyé par vous",
                it: "caricato da te",
            )
        });
        let title = one.title.as_deref();
        let from = one.from.as_deref().filter(|_| !one.uploaded);
        let details = [one.kind.as_deref(), title, from, person.as_deref()];
        let details = [&details[..], &[uploaded.as_deref(), unread.as_deref()]].concat();
        writeln!(out, "{}  {when}  {}", clean(short(&one.id)), join(&details))?;
    }
    Ok(())
}

pub(crate) fn saved_files(result: &Saved, out: &mut impl Write) -> anyhow::Result<()> {
    if result.files.is_empty() {
        return Ok(writeln!(out, "{}", none())?);
    }
    for file in &result.files {
        let done = if file.existed {
            tr!(
                en: "Already exists",
                de: "Bereits vorhanden",
                fr: "Existe déjà",
                it: "Esiste già",
            )
        } else {
            tr!(
                en: "Saved",
                de: "Gespeichert",
                fr: "Enregistré",
                it: "Salvato",
            )
        };
        writeln!(out, "{}{}", label(&done), file.path)?;
    }
    Ok(())
}
