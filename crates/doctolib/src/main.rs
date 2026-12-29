//! `doctolib`: CLI and MCP server for Doctolib.
//!
//! Unofficial, not affiliated with Doctolib.

mod logging;
mod output;
mod text;

use std::io::{self, IsTerminal as _, Write as _};
use std::process::ExitCode;

use clap::{ArgAction, Args, Parser, Subcommand};
use doctolib_core::{Client, Config, Country, SearchQuery};

use crate::output::Format;

/// CLI and MCP server for Doctolib (unofficial).
///
/// Reads <https://www.doctolib.de> without a login. All processes together
/// send at most one request per second, 600 per hour and 2000 per day.
#[derive(Debug, Parser)]
#[command(name = "doctolib", version, about)]
struct Cli {
    #[command(flatten)]
    global: Global,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Args)]
struct Global {
    /// How to print results: text, JSON or YAML.
    ///
    /// JSON is the default when the output is not a terminal. Errors are
    /// printed in the same format on stderr.
    #[arg(short, long, global = true, value_enum, env = "DOCTOLIB_OUTPUT")]
    output: Option<Format>,
    /// Log the requests to stderr: -v, -vv.
    ///
    /// `DOCTOLIB_LOG` sets the level instead, like `debug`, and
    /// `DOCTOLIB_LOG_FILE` writes the log to a file too. The log never holds
    /// search terms.
    #[arg(short, long, global = true, action = ArgAction::Count)]
    verbose: u8,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Find the specialities, practitioners and practices that fit a text.
    Keywords {
        /// The text, like `Zahnarzt` or a part of a name.
        text: String,
    },
    /// Search the practitioners and practices with a speciality at a place.
    ///
    /// The place is looked up on OpenStreetMap, which gets the text of the
    /// place and nothing else.
    Search {
        /// The speciality, like `Zahnarzt`, or its slug from `keywords`.
        speciality: String,
        /// A town, a postal code or an address.
        place: String,
        /// Only who speaks this language, a code like `en`. Can be repeated.
        #[arg(long = "language", value_name = "CODE")]
        languages: Vec<String>,
        /// Only who offers video consultations.
        #[arg(long)]
        telehealth: bool,
        /// The page of the results.
        #[arg(long, default_value_t = 1)]
        page: u32,
    },
    /// Show the practices of a profile, and what can be booked online.
    Profile {
        /// The address of the profile, as printed by `search`.
        url: String,
    },
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let format = cli
        .global
        .output
        .unwrap_or_else(|| Format::for_terminal(io::stdout().is_terminal()));
    let result = match logging::init(cli.global.verbose) {
        Ok(()) => run(cli.command, format).await,
        Err(error) => Err(error),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = io::stdout().flush();
            let body = output::failure(&error);
            let _ = output::show(&body, format, &mut io::stderr().lock(), text::error);
            ExitCode::FAILURE
        }
    }
}

fn client() -> anyhow::Result<Client> {
    let config = Config::new(Country::default(), &|name| std::env::var(name).ok());
    Ok(Client::new(&config)?)
}

async fn run(command: Command, format: Format) -> anyhow::Result<()> {
    let out = &mut io::stdout();
    match command {
        Command::Keywords { text } => {
            let result = client()?.keywords(&text).await?;
            output::show(&result, format, out, text::keywords)
        }
        Command::Search {
            speciality,
            place,
            languages,
            telehealth,
            page,
        } => {
            let query = SearchQuery {
                speciality,
                place,
                languages,
                telehealth,
                page,
            };
            let result = client()?.search(&query).await?;
            output::show(&result, format, out, text::search)
        }
        Command::Profile { url } => {
            let result = client()?.profile(&url).await?;
            output::show(&result, format, out, text::profile)
        }
    }
}
