//! The documents of the account, like prescriptions and invoices.

use jiff::Timestamp;
use jiff::civil::Date;
use serde::Deserialize;

use crate::keywords::full_name;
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

/// Which documents to keep.
#[derive(Debug, Clone, Default)]
pub struct DocumentFilter {
    /// The patient, or a part of the name in whole words.
    pub person: Option<String>,
    /// The kind on Doctolib, like `prescription`.
    pub kind: Option<String>,
    /// The first day.
    pub since: Option<Date>,
    pub unread: bool,
}

impl DocumentFilter {
    /// Whether it keeps every document.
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
    /// The day in Germany.
    pub fn day(&self) -> Option<Date> {
        let created: Timestamp = self.created.parse().ok()?;
        Some(Country::Germany.time_zone().to_datetime(created).date())
    }
}

impl Documents {
    /// Those with these ids, or the start of one.
    pub fn chosen(self, ids: &[String]) -> Result<Self, Error> {
        let mut documents: Vec<Document> = Vec::new();
        for id in ids {
            let start = id.trim();
            let mut found = self.documents.iter();
            let mut found = found
                .by_ref()
                .filter(|one| !start.is_empty() && one.id.starts_with(start));
            let missing = || Error::NotFound(format!("you have no document {start:?}"));
            let one = found.next().ok_or_else(missing)?;
            if found.next().is_some() {
                let message =
                    format!("several documents start with {start:?}: name more of the id");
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
    /// The documents of the account that fit, as Doctolib sorts them. Does not
    /// read them.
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
            // Doctolib can end a session earlier.
            Err(Error::LoginRequired) if old => {
                self.start(&mut session).await?;
                self.every().await?
            }
            documents => documents?,
        };
        documents.retain(|document| filter.fits(document));
        Ok(Documents { documents })
    }

    /// Every document, in a session that is there.
    async fn every(&self) -> Result<Vec<Document>, Error> {
        let mut documents = Vec::new();
        let mut page = 1;
        loop {
            let query = [("page", page.to_string())];
            let answer: Answer = self.http.get(PATH, &query).await?;
            // An empty page is the end, whatever else it says.
            let more = answer.last_page == Some(false) && !answer.documents.is_empty();
            documents.extend(answer.documents.into_iter().map(Item::document));
            if !more {
                return Ok(documents);
            }
            page += 1;
        }
    }

    /// The contents of a document.
    pub async fn content(&self, document: &Document) -> Result<Vec<u8>, Error> {
        drop(self.ready().await?);
        let path = document.path.as_deref();
        let url = path.and_then(|path| self.http.page(path));
        let missing = || Error::NotFound("the document has no file".to_owned());
        let content = self.http.download(url.ok_or_else(missing)?).await?;
        if !looks_like(&content, document.content_type.as_deref()) {
            return Err(Error::UnexpectedAnswer {
                path: "a document".to_owned(),
                reason: "it is not readable, maybe encrypted".to_owned(),
            });
        }
        Ok(content)
    }
}

/// Whether a file can be of this type. Doctolib encrypts some data, which
/// nobody could open.
fn looks_like(content: &[u8], kind: Option<&str>) -> bool {
    let start = &content[..content.len().min(1024)];
    match kind.unwrap_or_default().split(';').next() {
        Some("application/pdf") => start.windows(5).any(|part| part == b"%PDF-"),
        Some("image/jpeg") => start.starts_with(&[0xff, 0xd8, 0xff]),
        Some("image/png") => start.starts_with(b"\x89PNG"),
        _ => !content.is_empty(),
    }
}
