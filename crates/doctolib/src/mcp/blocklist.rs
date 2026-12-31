//! Tools for the user's blocklist.

use doctolib_core::{Country, Error};
use rmcp::handler::server::tool::schema_for_output;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::schemars::{self, JsonSchema};
use rmcp::{tool, tool_router};
use serde::Deserialize;

use super::{Server, plain, respond};
use crate::blocklist::{self, Blocklist, Entry};

/// Input of `doctolib_block`.
#[derive(Debug, Deserialize, JsonSchema)]
struct BlockParams {
    /// The `url` of a search result or any other Doctolib profile.
    url: String,
    /// A note for the user on why it's blocked, e.g. `private patients only`.
    note: Option<String>,
}

/// Input of `doctolib_unblock`.
#[derive(Debug, Deserialize, JsonSchema)]
struct UnblockParams {
    /// The profile's `url` from `doctolib_blocklist`.
    url: String,
}

impl Server {
    async fn block(&self, params: BlockParams) -> Result<Entry, Error> {
        let country = Country::of_url(&params.url).unwrap_or(self.context.country);
        let client = self.client(country).await?;
        let blocked = blocklist::block(&client, &params.url, params.note);
        blocked.await.map_err(plain)
    }
}

#[tool_router(router = blocklist_router, vis = "pub(super)")]
impl Server {
    #[tool(
        title = "Block a profile",
        description = "Adds a profile to the user's blocklist, which hides it from doctolib_search and doctolib_earliest. Useful for practices that keep coming up but don't suit the user, for example because they don't accept their insurance. If the profile is already blocked, its note is updated. Only changes a file on the user's computer, nothing on Doctolib. Undo it with doctolib_unblock.",
        annotations(
            title = "Block a profile",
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
        title = "Unblock a profile",
        description = "Removes a profile from the user's blocklist, so that it appears in doctolib_search and doctolib_earliest again. Fails with `not_found` if it isn't on the list. To include blocked profiles just once, use the `include_blocked` parameter of those tools instead.",
        annotations(
            title = "Unblock a profile",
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
        let entry = blocklist::unblock(&params.url);
        respond(entry.map_err(plain), |entry| {
            format!("unblocked: {}", entry.name)
        })
    }

    #[tool(
        title = "Show the blocklist",
        description = "Lists the practitioners and practices the user has hidden from doctolib_search and doctolib_earliest, with their notes. Takes no input.",
        annotations(
            title = "Show the blocklist",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        ),
        output_schema = schema_for_output::<Blocklist>()
    )]
    async fn doctolib_blocklist(&self) -> CallToolResult {
        respond(Blocklist::load().map_err(plain), |list| {
            format!("{} blocked", list.blocked.len())
        })
    }
}
