//! The tools for the documents of the account, once the user allows it.

use std::path::PathBuf;

use doctolib_core::model::Documents;
use doctolib_core::{DocumentFilter, Error};
use rmcp::handler::server::tool::schema_for_output;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::schemars::{self, JsonSchema};
use rmcp::{tool, tool_router};
use serde::Deserialize;

use super::{Server, day, respond};
use crate::agent;
use crate::documents::{self, Saved};
use crate::settings::AGENT_DOCUMENTS;

/// The input of `doctolib_documents`.
#[derive(Debug, Deserialize, JsonSchema)]
struct DocumentsParams {
    /// Only those of this person: a first name or a whole name, like `Mia`.
    person: Option<String>,
    /// Only this kind, as in the `kind` of the documents, like `prescription`.
    kind: Option<String>,
    /// Only those from this day on, like `2027-01-31`.
    since: Option<String>,
    /// Only those that the user has not opened yet. Default: false.
    #[serde(default)]
    unread: bool,
}

/// The input of `doctolib_download_documents`.
#[derive(Debug, Deserialize, JsonSchema)]
struct DownloadParams {
    /// The `id` of each document from `doctolib_documents`.
    ids: Vec<String>,
    /// The absolute path of the directory for the files. It is created if it
    /// is not there.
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
        self.account.documents(&filter).await
    }

    async fn download(&self, params: DownloadParams) -> Result<Saved, Error> {
        agent::allowed(&crate::env, AGENT_DOCUMENTS)?;
        if params.ids.is_empty() || !params.directory.is_absolute() {
            let message = "it needs ids and the absolute path of a directory";
            return Err(Error::InvalidInput(message.to_owned()));
        }
        let all = self.account.documents(&DocumentFilter::default()).await?;
        documents::save(&self.account, &all.chosen(&params.ids)?, &params.directory).await
    }
}

#[tool_router(router = documents_router, vis = "pub(super)")]
impl Server {
    #[tool(
        title = "Documents of the user",
        description = "Lists the documents in the user's account on Doctolib in Germany, like prescriptions and invoices, each with its day, kind, practice and the person it is for, not what is in them. These are health data, so use it only if the task needs them. To read one, save it with doctolib_download_documents. It fails with not_enabled until the user allows it in a terminal with `doctolib config set agent_documents on`, and with login_required without a sign-in: call doctolib_login.",
        annotations(
            title = "Documents of the user",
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
            format!("{} documents", found.documents.len())
        })
    }

    #[tool(
        title = "Save documents of the user",
        description = "Saves documents of the user from Doctolib as files in a directory on the computer that runs this server, and returns their paths. Get the ids from doctolib_documents. Files that are there already stay as they are. Doctolib may mark the documents as read. It fails with not_enabled until the user allows it in a terminal with `doctolib config set agent_documents on`, and with login_required without a sign-in.",
        annotations(
            title = "Save documents of the user",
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
            format!("{} files", saved.files.len())
        })
    }
}
