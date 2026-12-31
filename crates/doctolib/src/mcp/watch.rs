//! Tools for saved searches.

use doctolib_core::Error;
use rmcp::handler::server::tool::schema_for_output;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::schemars::{self, JsonSchema};
use rmcp::{tool, tool_router};
use serde::Deserialize;

use super::{EarliestParams, Server, SlotsParams, Used, day, plain, respond};
use crate::watch::{self, Listed, Results, Watches, What};

/// Input of `doctolib_watch`.
#[derive(Debug, Deserialize, JsonSchema)]
struct WatchParams {
    /// A search near a location, with the same fields as `doctolib_earliest`.
    /// `from` is ignored. Specify either this or `profile`.
    search: Option<EarliestParams>,
    /// A single profile, with the same fields as `doctolib_slots`. `from` and
    /// `days` are ignored.
    profile: Option<SlotsParams>,
    /// Last day to consider, e.g. `2027-01-31`. Defaults to 60 days from each
    /// check, which is also the maximum for a search. For a profile, it can be
    /// up to 180 days ahead.
    until: Option<String>,
}

/// Input of `doctolib_check_watches`.
#[derive(Debug, Deserialize, JsonSchema)]
struct CheckParams {
    /// Number of a saved search. Defaults to checking all of them.
    id: Option<u32>,
}

/// Input of `doctolib_unwatch`.
#[derive(Debug, Deserialize, JsonSchema)]
struct UnwatchParams {
    /// Number of the saved search, from `doctolib_watches`.
    id: u32,
}

impl Server {
    async fn save(&self, params: WatchParams, used: &mut Used) -> Result<Listed, Error> {
        let until = day(params.until.as_deref())?;
        let (country, what) = match (params.search, params.profile) {
            (Some(search), None) => {
                let (country, limit, block) = (
                    self.country(search.country),
                    search.limit,
                    !search.include_blocked,
                );
                let (query, wanted) = self.earliest_query(search, country, used)?;
                let what = What::Search {
                    query,
                    wanted,
                    limit,
                    block,
                };
                (country, what)
            }
            (None, Some(profile)) => {
                let (country, query) = self.slots_query(profile, used)?;
                (country, What::Profile { query })
            }
            _ => {
                let message = "specify either `search` or `profile`";
                return Err(Error::InvalidInput(message.to_owned()));
            }
        };
        let client = self.client(country).await?;
        let saved = watch::add(&client, country, what, until).await;
        saved.map_err(plain)
    }
}

#[tool_router(router = watch_router, vis = "pub(super)")]
impl Server {
    #[tool(
        title = "Save a search",
        description = "Saves a search for appointments, so that doctolib_check_watches can report what's new since the last check. Use it when nothing suitable is available and the user is waiting for a cancellation. It doesn't run on its own: someone has to call doctolib_check_watches from time to time. The search is only saved on the user's computer.",
        annotations(
            title = "Save a search",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = true
        ),
        output_schema = schema_for_output::<Listed>()
    )]
    async fn doctolib_watch(&self, Parameters(params): Parameters<WatchParams>) -> CallToolResult {
        let mut used = Used::new();
        let result = respond(self.save(params, &mut used).await, |saved| {
            format!("saved as {}: {}", saved.id, saved.title)
        });
        self.note(&used, result)
    }

    #[tool(
        title = "Check saved searches",
        description = "Runs the user's saved searches once and returns only appointments that are new since the last check; `new` is empty if there are none. The first check returns everything it finds. A slot that was taken and is available again counts as new. A search takes about a second per practitioner, so pass `id` to run just one. If a search fails, its result contains an `error` and the others are still returned.",
        annotations(
            title = "Check saved searches",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = true
        ),
        output_schema = schema_for_output::<Results>()
    )]
    async fn doctolib_check_watches(
        &self,
        Parameters(params): Parameters<CheckParams>,
    ) -> CallToolResult {
        let found = async {
            let country = watch::country(params.id).map_err(plain)?;
            let client = self.client(self.country(country)).await?;
            watch::check(&client, params.id).await.map_err(plain)
        };
        respond(found.await, |found| {
            let new: usize = found.results.iter().map(|result| result.new.len()).sum();
            format!("checked {}: {new} new", found.results.len())
        })
    }

    #[tool(
        title = "List saved searches",
        description = "Lists the user's saved searches with their numbers and when each was last checked. Takes no input and doesn't run them.",
        annotations(
            title = "List saved searches",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        ),
        output_schema = schema_for_output::<Watches>()
    )]
    async fn doctolib_watches(&self) -> CallToolResult {
        respond(watch::list().map_err(plain), |list| {
            format!("{} saved", list.watches.len())
        })
    }

    #[tool(
        title = "Delete a saved search",
        description = "Deletes a saved search by its number from doctolib_watches. Doesn't affect any appointments or anything on Doctolib.",
        annotations(
            title = "Delete a saved search",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        ),
        output_schema = schema_for_output::<Listed>()
    )]
    async fn doctolib_unwatch(
        &self,
        Parameters(params): Parameters<UnwatchParams>,
    ) -> CallToolResult {
        respond(watch::remove(params.id).map_err(plain), |removed| {
            format!("removed {}: {}", removed.id, removed.title)
        })
    }
}
