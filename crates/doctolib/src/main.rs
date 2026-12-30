//! `doctolib`: CLI and MCP server for Doctolib.
//!
//! Unofficial, not affiliated with Doctolib.

mod account;
mod booking;
mod completion;
mod firefox;
mod logging;
mod mcp;
mod output;
mod settings;
mod terminal;
mod text;
#[cfg(target_os = "macos")]
mod window;

use std::io::{self, IsTerminal as _, Write as _};
use std::process::ExitCode;

use clap::builder::{PossibleValuesParser, TypedValueParser as _};
use clap::{ArgAction, Args, CommandFactory as _, Parser, Subcommand};
use doctolib_core::model::Address;
use doctolib_core::{
    Account, CANCEL_REASONS, Client, Config, Country, Error, Keychain, Login, Order, SECTORS,
    SearchQuery, SlotsQuery, Wanted,
};
use jiff::civil::Date;

use crate::output::Format;
use crate::settings::{ConfigCommand, Given, Settings};

/// CLI and MCP server for Doctolib (unofficial).
///
/// Reads Doctolib in Germany, France and Italy, without a login except for your
/// own appointments, which work in Germany only. All processes together send at most one request per second,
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
    /// The country: de, fr or it. Default: the one of `config`, else de.
    ///
    /// The address of a profile names its country itself.
    #[arg(
        long, global = true, env = "DOCTOLIB_COUNTRY",
        value_parser = PossibleValuesParser::new(Country::ALL.map(Country::code))
            .map(|code| Country::from_code(&code).unwrap_or_default())
    )]
    country: Option<Country>,
    /// Ignore the settings of `doctolib config`.
    #[arg(long, global = true)]
    no_config: bool,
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
        /// Only what can be booked with this kind of insurance, in Germany.
        #[arg(long, value_enum)]
        insurance: Option<Insurance>,
        /// Only what you can book as a new patient of the practice.
        #[arg(long = "new")]
        new_patient: bool,
        /// The first day, like 2027-01-31. Default: today.
        #[arg(long)]
        from: Option<Date>,
        /// The number of days, 1 to 15.
        #[arg(long, default_value_t = 7)]
        days: u32,
    },
    /// Find the earliest free appointments with a speciality at a place.
    ///
    /// Checks practitioners with an appointment until tomorrow first, then
    /// those within 3 and 14 days, then the others, with one request each. It
    /// looks at the kind of appointment that Doctolib picks for the search,
    /// and says whether somebody else can have an earlier one.
    Earliest {
        #[command(flatten)]
        search: SearchArgs,
        /// Only kinds of appointments with this in their name, as whole words,
        /// like `Sprechstunde`. Can be repeated. Default: the kind that
        /// Doctolib picks, which can be a special one.
        #[arg(long = "reason", value_name = "NAME")]
        reasons: Vec<String>,
        /// Only what can be booked with this kind of insurance, in Germany.
        /// Takes about twice as long.
        #[arg(long, value_enum)]
        insurance: Option<Insurance>,
        /// Only what you can book as a new patient of the practice.
        #[arg(long = "new")]
        new_patient: bool,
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
    ///
    /// Those to come, and the last ones of the past.
    Appointments {
        /// All of the past.
        #[arg(long)]
        all: bool,
    },
    /// Book a free appointment, after `doctolib login`.
    ///
    /// Reserves it, shows what would be booked, and asks. Without a yes, it
    /// gives the appointment back. What needs more than your data, like
    /// questions of the practice or a referral, is left to the website.
    Book(BookArgs),
    /// Cancel one of your appointments, after `doctolib login`.
    ///
    /// Shows the appointment and asks.
    Cancel(CancelArgs),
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
    Logout {
        /// Also remove the e-mail and the password.
        #[arg(long)]
        all: bool,
    },
    /// Show and change your settings, like your country and insurance.
    ///
    /// They apply when a command does not say otherwise, also to the MCP
    /// server: country, insurance (public, private), languages (like en,tr),
    /// place, sectors (in France) and output (text, json, yaml).
    Config {
        #[command(subcommand)]
        command: Option<ConfigCommand>,
    },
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
    /// The speciality in the language of the country, like `Zahnarzt`, or its
    /// slug from `keywords`.
    speciality: String,
    /// A town, a postal code or an address. Default: the place of `config`.
    place: Option<String>,
    /// Only who speaks this language, a code like `en`. Can be repeated.
    #[arg(long = "language", value_name = "CODE")]
    languages: Vec<String>,
    /// Only who offers video consultations.
    #[arg(long)]
    telehealth: bool,
    /// Only who has a free appointment within this many days, 1 to 60.
    #[arg(long, value_name = "DAYS")]
    within: Option<u32>,
    /// Only who is in this sector of the French health insurance. Can be
    /// repeated.
    #[arg(long = "sector", value_name = "SECTOR", value_parser = SECTORS)]
    sectors: Vec<String>,
    /// Only women or only men. Leaves out practices, and whom Doctolib names
    /// no gender for.
    #[arg(long, value_enum)]
    gender: Option<Gender>,
}

impl SearchArgs {
    /// The search, with the settings where the command says nothing, and the
    /// names of those used.
    fn query(
        self,
        page: u32,
        context: &Context,
    ) -> anyhow::Result<(SearchQuery, Vec<&'static str>)> {
        let given = |list: Vec<String>| Some(list).filter(|list| !list.is_empty());
        let filters = Given {
            place: self.place,
            languages: given(self.languages),
            sectors: given(self.sectors),
        };
        let mut query = SearchQuery {
            speciality: self.speciality,
            telehealth: self.telehealth,
            within: self.within,
            gender: self.gender.map(Into::into),
            page,
            ..SearchQuery::default()
        };
        let Context { settings, country } = context;
        let used = settings.search(filters, *country, &mut query)?;
        Ok((query, used))
    }
}

/// Reads the address of a patient.
fn address(text: &str) -> Result<Address, String> {
    let address = Address::parse(text);
    address.ok_or_else(|| "it has to be like \"Musterweg 1, 12345 Musterstadt\"".to_owned())
}

/// What to book.
#[derive(Debug, Args)]
struct BookArgs {
    /// The address of the profile, as printed by `search`.
    url: String,
    /// The time, as printed by `slots`, like "2027-01-31 09:00".
    time: String,
    /// The kind of appointment: its number or a part of its name. Not
    /// needed if there is only one.
    #[arg(long)]
    reason: Option<String>,
    /// Your kind of insurance.
    #[arg(long, value_enum)]
    insurance: Option<Insurance>,
    /// The patient was at this practice before.
    #[arg(long)]
    known: bool,
    /// Whom it is for: the name of a person in your account. Default:
    /// you.
    #[arg(long = "for", value_name = "NAME")]
    person: Option<String>,
    /// The address of the patient, like "Musterweg 1, 12345 Musterstadt". Sent
    /// only if the practice wants one and your account has none. Else `book`
    /// asks for it.
    #[arg(long, value_parser = address)]
    address: Option<Address>,
    /// Book without asking.
    #[arg(long)]
    yes: bool,
}

/// What to cancel.
#[derive(Debug, Args)]
struct CancelArgs {
    /// The time of the appointment, like "2027-01-31 09:00", or its id in the
    /// JSON of `appointments`.
    appointment: String,
    /// Why, for the practice.
    #[arg(long, default_value = CANCEL_REASONS[0], value_parser = CANCEL_REASONS)]
    reason: String,
    /// A message to the practice.
    #[arg(long, default_value = "", hide_default_value = true)]
    message: String,
    /// Cancel without asking.
    #[arg(long)]
    yes: bool,
}

/// What applies to all commands.
#[derive(Debug)]
struct Context {
    settings: Settings,
    country: Country,
}

impl Context {
    /// Names the settings that a command uses, for people only: scripts read
    /// stderr too.
    fn note(&self, used: &[&str], format: Format) {
        let text = format == Format::Text;
        if let Some(note) = self.settings.note(used).filter(|_| text) {
            eprintln!("{note}");
        }
    }
}

/// A browser whose sign-in can be taken over.
#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum Browser {
    Firefox,
}

/// The gender of a practitioner.
#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum Gender {
    Female,
    Male,
}

impl From<Gender> for doctolib_core::Gender {
    fn from(gender: Gender) -> Self {
        match gender {
            Gender::Female => Self::Female,
            Gender::Male => Self::Male,
        }
    }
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
    let usual = Format::for_terminal(io::stdout().is_terminal());
    let settings = match &cli.command {
        // It reads the file itself, and says where it is if it is broken.
        Command::Config { .. } => Ok(Settings::load(&env).unwrap_or_default()),
        _ if cli.global.no_config => Ok(Settings::default()),
        _ => Settings::load(&env),
    };
    let stored = settings.as_ref().ok().and_then(|settings| settings.output);
    let format = cli.global.output.or(stored).unwrap_or(usual);
    let start = logging::init(cli.global.verbose).and(settings);
    let result = match start {
        Ok(settings) => {
            let country = settings.country(cli.global.country);
            run(cli.command, Context { settings, country }, format).await
        }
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

fn config(country: Country) -> Config {
    Config::new(country, &env)
}

fn client(country: Country) -> anyhow::Result<Client> {
    Ok(Client::new(&config(country))?)
}

/// The client for the country of `url`, or for `country` if it names none.
fn client_of(url: &str, country: Country) -> anyhow::Result<Client> {
    client(Country::of_url(url).unwrap_or(country))
}

/// The configuration for the account, which works in Germany only.
fn account_config(country: Country) -> anyhow::Result<Config> {
    if country != Country::Germany {
        let message = "your own appointments work in Germany only, with `--country de`";
        return Err(Error::InvalidInput(message.to_owned()).into());
    }
    Ok(config(country))
}

/// The account of the user, and a client for the same Doctolib.
fn account(country: Country) -> anyhow::Result<(Client, Account)> {
    let config = account_config(country)?;
    let client = Client::new(&config)?;
    let account = Account::new(&client, &config, Login::from_env(&env))?;
    Ok((client, account))
}

async fn login(country: Country, format: Format) -> anyhow::Result<()> {
    let out = &mut io::stdout();
    let config = account_config(country)?;
    let (keychain, terminal) = (Keychain::open(&env), io::stdin().is_terminal());
    #[cfg(target_os = "macos")]
    if let Ok(keychain) = &keychain
        && terminal
        && window::possible(&env)
    {
        let cookie = window::sign_in(&config.base_url, keychain).await?;
        return account::login(&config, Ok(keychain.clone()), &cookie, format, out).await;
    }
    let text = account::input(terminal, io::stdin())?;
    account::login(&config, keychain, &text, format, out).await
}

async fn appointments(all: bool, country: Country, format: Format) -> anyhow::Result<()> {
    let (_, account) = account(country)?;
    let result = signed_in(async || Ok(account.appointments(all).await?)).await;
    output::show(&result?, format, &mut io::stdout(), text::appointments)
}

/// Runs a command that needs a sign-in. If that has ended and somebody is
/// there, signs in and runs it once more. Nothing was changed when a sign-in is
/// required, so the command can start again.
#[cfg(target_os = "macos")]
async fn signed_in<T>(run: impl AsyncFn() -> anyhow::Result<T>) -> anyhow::Result<T> {
    let error = match run().await {
        Err(error) => error,
        done => return done,
    };
    let required = matches!(error.downcast_ref(), Some(Error::LoginRequired));
    let there = io::stdin().is_terminal() && io::stderr().is_terminal();
    let given = env(doctolib_core::account::ENV_SESSION).is_some_and(|given| !given.is_empty());
    let can = required && there && !given && window::possible(&env);
    let Some(keychain) = Keychain::open(&env).ok().filter(|_| can) else {
        return Err(error);
    };
    eprintln!("\nThe sign-in has ended.");
    let config = account_config(Country::Germany)?;
    let cookie = window::sign_in(&config.base_url, &keychain).await?;
    Account::login(&Client::new(&config)?, &config, &keychain, &cookie).await?;
    run().await
}

/// Elsewhere, there is no window to sign in.
#[cfg(not(target_os = "macos"))]
async fn signed_in<T>(run: impl AsyncFn() -> anyhow::Result<T>) -> anyhow::Result<T> {
    run().await
}

async fn book(args: BookArgs, context: &Context, format: Format) -> anyhow::Result<()> {
    let country = Country::of_url(&args.url).unwrap_or(context.country);
    let (client, account) = account(country)?;
    let mut used = Vec::new();
    let insurance = args.insurance.map(Into::into);
    let insurance = context.settings.insurance(insurance, country, &mut used);
    context.note(&used, format);
    let order = Order {
        url: args.url,
        start: args.time,
        reason: args.reason,
        insurance,
        known: args.known,
        person: args.person,
        address: args.address,
    };
    let run = async || booking::book(&account, &client, &order, args.yes).await;
    let booked = signed_in(run).await?;
    let Some(booked) = booked else {
        // Something can still wait for the answer.
        std::process::exit(1);
    };
    output::show(&booked, format, &mut io::stdout(), text::booked)
}

async fn cancel(args: CancelArgs, country: Country, format: Format) -> anyhow::Result<()> {
    let (_, account) = account(country)?;
    let (which, reason, message) = (&args.appointment, &args.reason, &args.message);
    let run = async || booking::cancel(&account, which, reason, message, args.yes).await;
    let canceled = signed_in(run).await?;
    let Some(canceled) = canceled else {
        std::process::exit(1);
    };
    output::show(&canceled, format, &mut io::stdout(), text::canceled)
}

async fn run(command: Command, context: Context, format: Format) -> anyhow::Result<()> {
    let out = &mut io::stdout();
    let country = context.country;
    match command {
        Command::Keywords { text } => {
            let result = client(country)?.keywords(&text).await?;
            output::show(&result, format, out, text::keywords)
        }
        Command::Search { search, page } => {
            let (query, used) = search.query(page, &context)?;
            context.note(&used, format);
            let result = client(country)?.search(&query).await?;
            output::show(&result, format, out, text::search)
        }
        Command::Slots {
            url,
            reason,
            insurance,
            new_patient,
            from,
            days,
        } => {
            let country = Country::of_url(&url).unwrap_or(country);
            let mut used = Vec::new();
            let insurance = insurance.map(Into::into);
            let insurance = context.settings.insurance(insurance, country, &mut used);
            context.note(&used, format);
            let query = SlotsQuery {
                url,
                reason,
                insurance,
                new_patient,
                from,
                days,
            };
            let result = client(country)?.slots(&query).await?;
            output::show(&result, format, out, text::slots)
        }
        Command::Earliest {
            search,
            reasons,
            insurance,
            new_patient,
            check,
            from,
        } => {
            let (query, mut used) = search.query(1, &context)?;
            let insurance = insurance.map(Into::into);
            let insurance = context.settings.insurance(insurance, country, &mut used);
            context.note(&used, format);
            let client = client(country)?;
            let wanted = Wanted {
                reasons,
                insurance,
                new_patient,
            };
            let result = client.earliest(&query, check, from, &wanted).await?;
            output::show(&result, format, out, text::earliest)
        }
        Command::Profile { url } => {
            let result = client_of(&url, country)?.profile(&url).await?;
            output::show(&result, format, out, text::profile)
        }
        Command::Appointments { all } => appointments(all, country, format).await,
        Command::Login {
            from: Some(Browser::Firefox),
        } => {
            let config = account_config(country)?;
            let cookie = firefox::sign_in(&env)?;
            account::login(&config, Keychain::open(&env), &cookie, format, out).await
        }
        Command::Login { from: None } => login(country, format).await,
        Command::Logout { all } => account::logout(Keychain::open(&env), all, format, out),
        Command::Book(args) => book(args, &context, format).await,
        Command::Cancel(args) => cancel(args, country, format).await,
        Command::Mcp => {
            // The account is in Germany, whatever the country of the searches.
            let config = config(Country::Germany);
            let german = Client::new(&config)?;
            let account = Account::new(&german, &config, Login::from_env(&env))?;
            mcp::serve(german, account, context).await
        }
        Command::Config { command } => {
            settings::run(command.unwrap_or(ConfigCommand::Show), &env, format, out)
        }
        Command::Completion { shell } => Ok(completion::script(shell, out)?),
    }
}
