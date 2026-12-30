//! `doctolib`: CLI and MCP server for Doctolib.
//!
//! Unofficial, not affiliated with Doctolib.

mod account;
mod completion;
mod firefox;
mod logging;
mod mcp;
mod output;
mod text;
#[cfg(target_os = "macos")]
mod window;

use std::io::{self, IsTerminal as _, Write as _};
use std::process::ExitCode;

use clap::{ArgAction, Args, CommandFactory as _, Parser, Subcommand};
use doctolib_core::{Account, Client, Config, Country, Keychain, Login, SearchQuery, SlotsQuery};
use jiff::civil::Date;

use crate::output::Format;

/// CLI and MCP server for Doctolib (unofficial).
///
/// Reads <https://www.doctolib.de>, without a login except for your own
/// appointments. All processes together send at most one request per second,
/// 600 per hour and 2000 per day.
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
        #[command(flatten)]
        search: SearchArgs,
        /// The page of the results.
        #[arg(long, default_value_t = 1)]
        page: u32,
    },
    /// List the free appointments of a profile.
    Slots {
        /// The address of the profile, as printed by `search`.
        url: String,
        /// The kind of appointment: its number or a part of its name, as
        /// printed by `profile`. Not needed if there is only one.
        #[arg(long)]
        reason: Option<String>,
        /// Only what can be booked with this kind of insurance.
        #[arg(long, value_enum)]
        insurance: Option<Insurance>,
        /// The first day, like 2027-01-31. Default: today.
        #[arg(long)]
        from: Option<Date>,
        /// The number of days, 1 to 15.
        #[arg(long, default_value_t = 7)]
        days: u32,
    },
    /// Find the earliest free appointments with a speciality at a place.
    ///
    /// Checks the first practitioners of the search, with one request each,
    /// for the kind of appointment that Doctolib picks for the search. The
    /// others can have earlier appointments.
    Earliest {
        #[command(flatten)]
        search: SearchArgs,
        /// How many practitioners to check, 1 to 50.
        #[arg(long, default_value_t = 10)]
        check: usize,
        /// The first day, like 2027-01-31. Default: today.
        #[arg(long)]
        from: Option<Date>,
    },
    /// Show the practices of a profile, and what can be booked online.
    Profile {
        /// The address of the profile, as printed by `search`.
        url: String,
    },
    /// List your own appointments, after `doctolib login`.
    Appointments,
    /// Sign in to Doctolib, for your own appointments.
    ///
    /// On macOS, opens a small window with the page of Doctolib to sign in.
    /// With `--from firefox`, takes over the sign-in of Firefox. Else, or with
    /// a pipe, reads a cookie of your browser from stdin.
    /// Stores the sign-in in the keychain of the system, if Doctolib accepts
    /// it.
    #[command(after_help = account::HOW)]
    Login {
        /// Take over the sign-in of this browser, which has to be open.
        #[arg(long, value_enum, value_name = "BROWSER")]
        from: Option<Browser>,
    },
    /// Remove the sign-in from the keychain. Your browser stays signed in.
    Logout,
    /// Serve the same functions as an MCP server, on stdin and stdout.
    Mcp,
    /// Print the completion script for a shell.
    ///
    /// The script calls `doctolib` from the `PATH` on every completion, which
    /// never contacts Doctolib. Load the script from doctolib when the shell
    /// starts, as shown below, so that it follows updates.
    #[command(after_help = completion::INSTALL)]
    Completion {
        /// The shell, by name or by path like `$SHELL`.
        #[arg(value_parser = completion::ShellParser, env = "SHELL", hide_env_values = true, allow_hyphen_values = true)]
        shell: completion::Shell,
    },
}

#[derive(Debug, Args)]
struct SearchArgs {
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
}

impl SearchArgs {
    fn query(self, page: u32) -> SearchQuery {
        SearchQuery {
            speciality: self.speciality,
            place: self.place,
            languages: self.languages,
            telehealth: self.telehealth,
            page,
        }
    }
}

/// A browser whose sign-in can be taken over.
#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum Browser {
    Firefox,
}

/// The kind of insurance of the patient.
#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum Insurance {
    Public,
    Private,
}

impl From<Insurance> for doctolib_core::Insurance {
    fn from(insurance: Insurance) -> Self {
        match insurance {
            Insurance::Public => Self::Public,
            Insurance::Private => Self::Private,
        }
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    completion::complete(Cli::command);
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

/// The environment variables.
fn env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn config() -> Config {
    Config::new(Country::default(), &env)
}

fn client() -> anyhow::Result<Client> {
    Ok(Client::new(&config())?)
}

async fn run(command: Command, format: Format) -> anyhow::Result<()> {
    let out = &mut io::stdout();
    match command {
        Command::Keywords { text } => {
            let result = client()?.keywords(&text).await?;
            output::show(&result, format, out, text::keywords)
        }
        Command::Search { search, page } => {
            let result = client()?.search(&search.query(page)).await?;
            output::show(&result, format, out, text::search)
        }
        Command::Slots {
            url,
            reason,
            insurance,
            from,
            days,
        } => {
            let query = SlotsQuery {
                url,
                reason,
                insurance: insurance.map(Into::into),
                from,
                days,
            };
            let result = client()?.slots(&query).await?;
            output::show(&result, format, out, text::slots)
        }
        Command::Earliest {
            search,
            check,
            from,
        } => {
            let query = search.query(1);
            let result = client()?.earliest(&query, check, from).await?;
            output::show(&result, format, out, text::earliest)
        }
        Command::Profile { url } => {
            let result = client()?.profile(&url).await?;
            output::show(&result, format, out, text::profile)
        }
        Command::Appointments => {
            let account = Account::new(&client()?, &config(), Login::from_env(&env))?;
            let result = account.appointments().await?;
            output::show(&result, format, out, text::appointments)
        }
        Command::Login {
            from: Some(Browser::Firefox),
        } => {
            let cookie = firefox::sign_in(&env)?;
            account::login(&config(), Keychain::open(&env), &cookie, format, out).await
        }
        Command::Login { from: None } => {
            let (keychain, terminal) = (Keychain::open(&env), io::stdin().is_terminal());
            #[cfg(target_os = "macos")]
            if terminal && keychain.is_ok() && window::possible(&env) {
                let cookie = window::sign_in(&config().base_url)?;
                return account::login(&config(), keychain, &cookie, format, out).await;
            }
            let text = account::input(terminal, io::stdin())?;
            account::login(&config(), keychain, &text, format, out).await
        }
        Command::Logout => account::logout(Keychain::open(&env), format, out),
        Command::Mcp => {
            let client = client()?;
            let account = Account::new(&client, &config(), Login::from_env(&env))?;
            mcp::serve(client, account).await
        }
        Command::Completion { shell } => Ok(completion::script(shell, out)?),
    }
}
