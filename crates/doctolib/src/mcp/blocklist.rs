//! The tools for the blocklist of the user.

use doctolib_core::{Country, Error};
use rmcp::handler::server::tool::schema_for_output;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::schemars::{self, JsonSchema};
use rmcp::{tool, tool_router};
use serde::Deserialize;

use super::{Server, plain, respond};
use crate::blocklist::{self, Blocklist, Entry};

/// The input of `doctolib_block`.
#[derive(Debug, Deserialize, JsonSchema)]
struct BlockParams {
    /// The `url` of a search result, or of any profile on Doctolib.
    url: String,
    /// Why, for the user, like `only for self-payers`.
    note: Option<String>,
}

/// The input of `doctolib_unblock`.
#[derive(Debug, Deserialize, JsonSchema)]
struct UnblockParams {
    /// The `url` of the profile, as in `doctolib_blocklist`.
    url: String,
}

impl Server {
    async fn block(&self, params: BlockParams) -> Result<Entry, Error> {
        let country = Country::of_url(&params.url).unwrap_or(self.context.country);
        let client = self.client(country)?;
        let blocked = blocklist::block(&client, &params.url, params.note, &crate::env);
        blocked.await.map_err(plain)
    }
}

#[tool_router(router = blocklist_router, vis = "pub(super)")]
impl Server {
    #[tool(
        title = "Block a practitioner or a practice",
        description = "Puts a profile on the blocklist of the user, so that doctolib_search and doctolib_earliest leave it out from now on. Useful for practices that come up again and again and do not fit, like those that offer nothing for the insurance of the user. A profile that is blocked already gets the new note. It changes only a file on the computer of the user, nothing on Doctolib, and doctolib_unblock undoes it.",
        annotations(
            title = "Block a practitioner or a practice",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        ),
        output_schema = schema_for_output::<Entry>()
    )]
    async fn doctolib_block(&self, Parameters(params): Parameters<BlockParams>) -> CallToolResult {
        respond(self.block(params).await, |entry| {
            format!("blocked: {}", entry.name)
        })
    }

    #[tool(
        title = "Unblock a practitioner or a practice",
        description = "Takes a profile off the blocklist of the user, so that doctolib_search and doctolib_earliest find it again. Fails with not_found if it is not on the list. To see blocked results once, use `include_blocked` of these tools instead.",
        annotations(
            title = "Unblock a practitioner or a practice",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        ),
        output_schema = schema_for_output::<Entry>()
    )]
    async fn doctolib_unblock(
        &self,
        Parameters(params): Parameters<UnblockParams>,
    ) -> CallToolResult {
        let entry = blocklist::unblock(&params.url, &crate::env);
        respond(entry.map_err(plain), |entry| {
            format!("unblocked: {}", entry.name)
        })
    }

    #[tool(
        title = "Blocklist of the user",
        description = "Lists the practitioners and practices that the user does not want to see in doctolib_search and doctolib_earliest, each with the reason if there is one. Takes no input.",
        annotations(
            title = "Blocklist of the user",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        ),
        output_schema = schema_for_output::<Blocklist>()
    )]
    async fn doctolib_blocklist(&self) -> CallToolResult {
        respond(Blocklist::load(&crate::env).map_err(plain), |list| {
            format!("{} blocked", list.blocked.len())
        })
    }
}
