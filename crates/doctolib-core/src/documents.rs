//! Documents in the user's account, such as prescriptions and invoices.

use jiff::Timestamp;
use jiff::civil::Date;
use serde::Deserialize;

use crate::lookup::full_name;
use crate::model::{Document, Documents, called};
use crate::{Account, Country, Error};

const PATH: &str = "/account/documents.json";

#[derive(Deserialize)]
struct Answer {
    documents: Vec<Item>,
    last_page: Option<bool>,
}

#[derive(Deserialize)]
struct Item {
    id: String,
    created_at: String,
    kind: Option<String>,
    title: Option<String>,
    creator_label: Option<String>,
    content_type: Option<String>,
    is_created_by_self: Option<bool>,
    viewed_at: Option<String>,
    master_patient: Option<Patient>,
    download_path: Option<String>,
}

#[derive(Deserialize)]
struct Patient {
    first_name: Option<String>,
    last_name: Option<String>,
}

impl Item {
    fn document(self) -> Document {
        let own = self.is_created_by_self.unwrap_or(false);
        // Doctolib sends "-" if there is no sender.
        let named = |text: &String| text.chars().any(char::is_alphanumeric);
        let patient = self
            .master_patient
            .map(|p| full_name(&[p.first_name, p.last_name]));
        Document {
            id: self.id,
            created: self.created_at,
            kind: self.kind,
            title: self.title.filter(named),
            from: self.creator_label.filter(named),
            patient: patient.filter(|name| !name.is_empty()),
            content_type: self.content_type,
            unread: self.viewed_at.is_none() && !own,
            uploaded: own,
            path: self.download_path,
        }
    }
}

/// Criteria for selecting documents.
#[derive(Debug, Clone, Default)]
pub struct DocumentFilter {
    /// Name of the patient; matches whole words.
    pub person: Option<String>,
    /// Doctolib's name for the document type, e.g. `prescription`.
    pub kind: Option<String>,
    /// Earliest date.
    pub since: Option<Date>,
    pub unread: bool,
}

impl DocumentFilter {
    /// Whether the filter matches everything.
    pub fn is_empty(&self) -> bool {
        self.person.is_none() && self.kind.is_none() && self.since.is_none() && !self.unread
    }

    fn fits(&self, document: &Document) -> bool {
        let person = self.person.as_deref();
        let kind = self.kind.as_deref();
        let is = |kind: &str| {
            let known = document.kind.as_deref().unwrap_or_default();
            known.eq_ignore_ascii_case(kind.trim())
        };
        person.is_none_or(|name| called(document.patient.as_deref(), name))
            && kind.is_none_or(is)
            && self
                .since
                .is_none_or(|since| document.day().is_some_and(|day| day >= since))
            && (document.unread || !self.unread)
    }
}

impl Document {
    /// Date in the German time zone.
    pub fn day(&self) -> Option<Date> {
        let created: Timestamp = self.created.parse().ok()?;
        Some(Country::Germany.time_zone().to_datetime(created).date())
    }
}

impl Documents {
    /// Selects documents by ID or ID prefix.
    pub fn chosen(self, ids: &[String]) -> Result<Self, Error> {
        let mut documents: Vec<Document> = Vec::new();
        for id in ids {
            let start = id.trim();
            let mut found = self.documents.iter();
            let mut found = found
                .by_ref()
                .filter(|one| !start.is_empty() && one.id.starts_with(start));
            let missing = || Error::NotFound(format!("no document found with ID {start:?}"));
            let one = found.next().ok_or_else(missing)?;
            if found.next().is_some() {
                let message =
                    format!("several document IDs start with {start:?}: use more characters");
                return Err(Error::InvalidInput(message));
            }
            if !documents.contains(one) {
                documents.push(one.clone());
            }
        }
        Ok(Self { documents })
    }
}

impl Account {
    /// Lists the documents that match the filter, in Doctolib's order. Doesn't
    /// open them.
    pub async fn documents(&self, filter: &DocumentFilter) -> Result<Documents, Error> {
        if filter
            .person
            .as_ref()
            .is_some_and(|name| name.trim().is_empty())
        {
            return Err(Error::InvalidInput("the name is empty".to_owned()));
        }
        let old = self.session.lock().await.fresh();
        let mut session = self.ready().await?;
        let mut documents = match self.every().await {
            // Doctolib may have ended the session early.
            Err(Error::LoginRequired) if old => {
                self.start(&mut session).await?;
                self.every().await?
            }
            documents => documents?,
        };
        documents.retain(|document| filter.fits(document));
        Ok(Documents { documents })
    }

    /// All documents. Requires an active session.
    async fn every(&self) -> Result<Vec<Document>, Error> {
        let mut documents = Vec::new();
        let mut page = 1;
        loop {
            let query = [("page", page.to_string())];
            let answer: Answer = self.http.get(PATH, &query).await?;
            // Stop at an empty page, no matter what the metadata says.
            let more = answer.last_page == Some(false) && !answer.documents.is_empty();
            documents.extend(answer.documents.into_iter().map(Item::document));
            if !more {
                return Ok(documents);
            }
            page += 1;
        }
    }

    /// Downloads a document's file.
    pub async fn content(&self, document: &Document) -> Result<Vec<u8>, Error> {
        drop(self.ready().await?);
        let path = document.path.as_deref();
        let url = path.and_then(|path| self.http.page(path));
        let missing = || Error::NotFound("this document has no file".to_owned());
        let content = self.http.download(url.ok_or_else(missing)?).await?;
        if !looks_like(&content, document.content_type.as_deref()) {
            return Err(Error::UnexpectedAnswer {
                path: "a document".to_owned(),
                reason: "the file is unreadable and may be encrypted".to_owned(),
            });
        }
        Ok(content)
    }
}

/// Checks that the file matches its declared type. Doctolib encrypts some
/// data, and an encrypted file would be useless.
fn looks_like(content: &[u8], kind: Option<&str>) -> bool {
    let start = &content[..content.len().min(1024)];
    match kind.unwrap_or_default().split(';').next() {
        Some("application/pdf") => start.windows(5).any(|part| part == b"%PDF-"),
        Some("image/jpeg") => start.starts_with(&[0xff, 0xd8, 0xff]),
        Some("image/png") => start.starts_with(b"\x89PNG"),
        _ => !content.is_empty(),
    }
}
