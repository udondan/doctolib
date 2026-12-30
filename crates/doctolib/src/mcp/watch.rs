//! The tools for saved searches.

use doctolib_core::Error;
use rmcp::handler::server::tool::schema_for_output;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::schemars::{self, JsonSchema};
use rmcp::{tool, tool_router};
use serde::Deserialize;

use super::{EarliestParams, Server, SlotsParams, Used, day, plain, respond};
use crate::watch::{self, Listed, Results, Watches, What};

/// The input of `doctolib_watch`.
#[derive(Debug, Deserialize, JsonSchema)]
struct WatchParams {
    /// A search at a place, like the input of `doctolib_earliest`. `from` does
    /// not count. Either this or `profile`.
    search: Option<EarliestParams>,
    /// The free times of one profile, like the input of `doctolib_slots`.
    /// `from` and `days` do not count.
    profile: Option<SlotsParams>,
    /// Only appointments up to this day, like `2027-01-31`. Default: 60 days
    /// from each check, which is also the most for a search. A profile can have
    /// up to 180 days.
    until: Option<String>,
}

/// The input of `doctolib_check_watches`.
#[derive(Debug, Deserialize, JsonSchema)]
struct CheckParams {
    /// The number of one saved search. Default: all, one after the other.
    id: Option<u32>,
}

/// The input of `doctolib_unwatch`.
#[derive(Debug, Deserialize, JsonSchema)]
struct UnwatchParams {
    /// The number of the saved search, from `doctolib_watches`.
    id: u32,
}

impl Server {
    async fn save(&self, params: WatchParams, used: &mut Used) -> Result<Listed, Error> {
        let until = day(params.until.as_deref())?;
        let (country, what) = match (params.search, params.profile) {
            (Some(search), None) => {
                let (country, check, block) = (
                    self.country(search.country),
                    search.check,
                    !search.include_blocked,
                );
                let (query, wanted) = self.earliest_query(search, country, used)?;
                let what = What::Search {
                    query,
                    wanted,
                    check,
                    block,
                };
                (country, what)
            }
            (None, Some(profile)) => {
                let (country, query) = self.slots_query(profile, used)?;
                (country, What::Profile { query })
            }
            _ => {
                let message = "give either `search` or `profile`";
                return Err(Error::InvalidInput(message.to_owned()));
            }
        };
        let client = self.client(country)?;
        let saved = watch::add(&client, country, what, until).await;
        saved.map_err(plain)
    }
}

#[tool_router(router = watch_router, vis = "pub(super)")]
impl Server {
    #[tool(
        title = "Save a search",
        description = "Saves a search for free appointments, so that doctolib_check_watches can tell what is new since the last time. Use it when nothing fits now and the user waits for a cancellation. It does not search on its own: somebody has to call doctolib_check_watches from time to time. Saves only on the computer of the user.",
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
        title = "Check the saved searches",
        description = "Runs the saved searches once and returns only the appointments that are new since the last check: `new` is empty if there are none. The first check returns everything it finds. One that was gone and is free again counts as new. A search takes about a second for each practitioner, so pass `id` to check only one. A search that failed has an `error`, and the others still count.",
        annotations(
            title = "Check the saved searches",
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
        let found = watch::check(&self.client, params.id).await;
        respond(found.map_err(plain), |found| {
            let new: usize = found.results.iter().map(|result| result.new.len()).sum();
            format!("checked {}: {new} new", found.results.len())
        })
    }

    #[tool(
        title = "Saved searches",
        description = "Lists the saved searches with their numbers and when they were checked last. Takes no input, and does not search.",
        annotations(
            title = "Saved searches",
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
        title = "Remove a saved search",
        description = "Removes a saved search by its number from doctolib_watches. Changes nothing on Doctolib and no appointment.",
        annotations(
            title = "Remove a saved search",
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
