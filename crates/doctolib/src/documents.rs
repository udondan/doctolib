//! Saves documents from the user's account as files.

use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use doctolib_core::model::{Document, Documents};
use doctolib_core::{Account, Error, tr};
use rmcp::schemars::{self, JsonSchema};
use serde::Serialize;

/// Result of a download.
#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct Saved {
    pub(crate) files: Vec<SavedFile>,
}

/// A downloaded document.
#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct SavedFile {
    /// ID of the document.
    id: String,
    pub(crate) path: String,
    /// Whether the file already existed and was left unchanged.
    pub(crate) existed: bool,
}

/// Downloads documents to a directory, creating it if necessary. Skips files
/// that already exist without sending a request.
pub(crate) async fn save(
    account: &Account,
    documents: &Documents,
    directory: &Path,
) -> Result<Saved, Error> {
    let failed = |path: &Path, error: std::io::Error| {
        let path = path.display();
        Error::InvalidInput(tr!(
            en: "can't write {path}: {error}",
            de: "{path} lässt sich nicht schreiben: {error}",
            fr: "impossible d'écrire {path} : {error}",
            it: "impossibile scrivere {path}: {error}",
        ))
    };
    fs::create_dir_all(directory).map_err(|error| failed(directory, error))?;
    let mut files = Vec::new();
    for document in &documents.documents {
        let path = directory.join(file_name(document));
        let existed = path.exists();
        if !existed {
            let content = account.content(document).await?;
            write(&path, &content).map_err(|error| failed(&path, error))?;
        }
        files.push(SavedFile {
            id: document.id.clone(),
            path: path.display().to_string(),
            existed,
        });
    }
    Ok(Saved { files })
}

/// Creates a file that only the user can read. Removes it again if writing
/// fails.
fn write(path: &PathBuf, content: &[u8]) -> std::io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let written = options.open(path)?.write_all(content);
    written.inspect_err(|_| drop(fs::remove_file(path)))
}

/// Builds a file name like `2027-01-31 prescription Praxis Muster
/// 1a2b3c4d.pdf`.
fn file_name(document: &Document) -> String {
    let day = document.day().map(|day| day.to_string());
    let what = document.title.as_deref().or(document.kind.as_deref());
    let parts = [
        day.as_deref(),
        what,
        document.from.as_deref(),
        Some(short(&document.id)),
    ];
    let parts = parts.into_iter().flatten().map(plain);
    let parts: Vec<String> = parts.filter(|part| !part.is_empty()).collect();
    let kind = document.content_type.as_deref().unwrap_or_default();
    let ending = match kind.split(';').next().unwrap_or_default() {
        "application/pdf" => ".pdf",
        "image/jpeg" => ".jpg",
        "image/png" => ".png",
        _ => "",
    };
    format!("{}{ending}", parts.join(" "))
}

/// Shortens an ID to a prefix that's enough to identify a document.
pub(crate) fn short(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

/// Makes text safe for file names on any system and limits its length.
fn plain(text: &str) -> String {
    let fits = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
    let words = text.split(|c| !fits(c)).filter(|word| !word.is_empty());
    let text = words.collect::<Vec<_>>().join(" ");
    let text: String = text.chars().take(60).collect();
    text.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document() -> Document {
        Document {
            id: "1a2b3c4d-0000-4000-8000-000000000000".into(),
            created: "2027-01-31T23:30:00.000Z".into(),
            kind: Some("prescription".into()),
            title: None,
            from: Some("Dr. Erika Muster / ../Praxis".into()),
            patient: None,
            content_type: Some("application/pdf".into()),
            unread: true,
            uploaded: false,
            path: None,
        }
    }

    #[test]
    fn builds_file_names() {
        let mut one = document();
        let name = "2027-02-01 prescription Dr Erika Muster Praxis 1a2b3c4d.pdf";
        assert_eq!(file_name(&one), name);
        one.title = Some("x".repeat(80));
        (one.from, one.created) = (None, "soon".into());
        for (kind, ending) in [("image/jpeg", ".jpg"), ("image/png", ".png"), ("a/b", "")] {
            one.content_type = Some(kind.into());
            let name = format!("{} 1a2b3c4d{ending}", "x".repeat(60));
            assert_eq!(file_name(&one), name);
        }
        assert_eq!(short("1"), "1");
    }

    #[test]
    fn never_overwrites_a_file() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("a.pdf");
        write(&path, b"one").unwrap();
        assert!(write(&path, b"two").is_err());
        assert_eq!(fs::read(&path).unwrap(), b"one");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }
}
