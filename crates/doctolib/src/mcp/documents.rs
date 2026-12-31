//! Tools for the user's documents, which the user has to enable first.

use std::path::PathBuf;

use doctolib_core::model::Documents;
use doctolib_core::{Country, DocumentFilter, Error};
use rmcp::handler::server::tool::schema_for_output;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::schemars::{self, JsonSchema};
use rmcp::{tool, tool_router};
use serde::Deserialize;

use super::{Server, amount, day, respond};
use crate::agent;
use crate::documents::{self, Saved};
use crate::settings::AGENT_DOCUMENTS;

/// Input of `doctolib_documents`.
#[derive(Debug, Deserialize, JsonSchema)]
struct DocumentsParams {
    /// Country whose site to use: `de` (Germany), `fr` (France) or `it`
    /// (Italy). Defaults to the user's setting, then `de`.
    country: Option<Country>,
    /// Only documents for this person, by first name or full name, e.g. `Mia`.
    person: Option<String>,
    /// Only documents of this type, using a value from the `kind` field, e.g.
    /// `prescription`.
    kind: Option<String>,
    /// Only documents from this date onwards, e.g. `2027-01-31`.
    since: Option<String>,
    /// Only documents the user hasn't opened yet. Defaults to false.
    #[serde(default)]
    unread: bool,
}

/// Input of `doctolib_download_documents`.
#[derive(Debug, Deserialize, JsonSchema)]
struct DownloadParams {
    /// Country whose site to use: `de` (Germany), `fr` (France) or `it`
    /// (Italy). Defaults to the user's setting, then `de`.
    country: Option<Country>,
    /// The `id` of each document, from `doctolib_documents`.
    ids: Vec<String>,
    /// Absolute path of the target directory. Created if it doesn't exist.
    directory: PathBuf,
}

impl Server {
    async fn list_documents(&self, params: DocumentsParams) -> Result<Documents, Error> {
        agent::allowed(&crate::env, AGENT_DOCUMENTS)?;
        let filter = DocumentFilter {
            person: params.person,
            kind: params.kind,
            since: day(params.since.as_deref())?,
            unread: params.unread,
        };
        let country = self.country(params.country);
        self.all_documents(country, &filter).await
    }

    async fn all_documents(
        &self,
        country: Country,
        filter: &DocumentFilter,
    ) -> Result<Documents, Error> {
        let account = self.account(country)?;
        let mut found = account.documents(filter).await;
        if self.renewed(country, &mut found).await {
            found = account.documents(filter).await;
        }
        found
    }

    async fn download(&self, params: DownloadParams) -> Result<Saved, Error> {
        agent::allowed(&crate::env, AGENT_DOCUMENTS)?;
        if params.ids.is_empty() || !params.directory.is_absolute() {
            let message = "specify document IDs and the absolute path of a directory";
            return Err(Error::InvalidInput(message.to_owned()));
        }
        let country = self.country(params.country);
        let all = self
            .all_documents(country, &DocumentFilter::default())
            .await?;
        documents::save(
            self.account(country)?,
            &all.chosen(&params.ids)?,
            &params.directory,
        )
        .await
    }
}

#[tool_router(router = documents_router, vis = "pub(super)")]
impl Server {
    #[tool(
        title = "List the user's documents",
        description = "Lists the documents in the user's Doctolib account, such as prescriptions and invoices, with date, type, sender and patient, but not their contents. This is health data, so only use it if the task requires it. To read a document, download it with doctolib_download_documents. Fails with `not_enabled` until the user runs `doctolib config set agent_documents on` in a terminal, and with `login_required` if they aren't signed in; call doctolib_login in that case.",
        annotations(
            title = "List the user's documents",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        ),
        output_schema = schema_for_output::<Documents>()
    )]
    async fn doctolib_documents(
        &self,
        Parameters(params): Parameters<DocumentsParams>,
    ) -> CallToolResult {
        respond(self.list_documents(params).await, |found| {
            amount(found.documents.len(), "document", "documents")
        })
    }

    #[tool(
        title = "Download the user's documents",
        description = "Downloads documents from the user's Doctolib account to a directory on the computer running this server and returns the file paths. Get the IDs from doctolib_documents. Existing files are never overwritten. Doctolib may mark downloaded documents as read. Fails with `not_enabled` until the user runs `doctolib config set agent_documents on` in a terminal, and with `login_required` if they aren't signed in.",
        annotations(
            title = "Download the user's documents",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        ),
        output_schema = schema_for_output::<Saved>()
    )]
    async fn doctolib_download_documents(
        &self,
        Parameters(params): Parameters<DownloadParams>,
    ) -> CallToolResult {
        respond(self.download(params).await, |saved| {
            amount(saved.files.len(), "file", "files")
        })
    }
}
